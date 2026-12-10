// uikit-tap: build Darling's UIKit from source (runtime/ios/scripts) plus the uikit_tap app on
// Linux, install UIKit into the prefix, then drive the app with `macbox --backend darling`:
// find the blue button in a screenshot, tap it twice, check TAP 1 / TAP 2 and the label change.
// SPDX-License-Identifier: MIT OR Apache-2.0
import { macbox, pixelDiff, SRC } from '../lib/common.mjs'
import { sleep } from '../lib/harness.mjs'
import { darlingDisplay, findWindow } from './darling_notes.mjs'

const STATE = '/tmp/eval-uikit-state'
const ENV = `MACBOX_DARLING_STATE=${STATE}`
const DHEAD = '0f49f030b4db8edf0c57275bd3dbe6742f5699bb' // Darling HEAD pinned in runtime/ios/PLAN.md
const OUT = '/home/user/uikout'
const TIMEBOX_MS = 20 * 60_000

export default {
  name: 'uikit-tap',
  description: 'Darling UIKit built from source (runtime/ios/scripts) + uikit_tap.m on Linux; launched and tapped twice through `macbox --backend darling`; asserts TAP 1/TAP 2 in the app log and the label change in screenshots.',
  async run(ctx) {
    const box = ctx.box
    const t0 = Date.now()
    await macbox(box, '--backend darling shutdown', { env: ENV })
    // 1. SDK headers (tag clone + 78 shallow submodules) and sparse Darling HEAD (UIKit sources).
    const sdk = await ctx.time('setup_sdk', () =>
      box.sh(`test -d /home/user/dt/src/external || bash ${SRC}/runtime/ios/scripts/setup_sdk.sh > /tmp/eval-uikit-sdk.log 2>&1; tail -2 /tmp/eval-uikit-sdk.log; test -d /home/user/dt/Developer`, { timeoutMs: TIMEBOX_MS }),
    )
    const head = await ctx.time('clone_darling_head', () =>
      box.sh(
        `test -d /home/user/dhead/src/frameworks/UIKit || (git clone -q --filter=blob:none --sparse https://github.com/darlinghq/darling.git /home/user/dhead && cd /home/user/dhead && git checkout -q ${DHEAD} && git sparse-checkout set src/frameworks/UIKit tests) > /tmp/eval-uikit-head.log 2>&1; ls /home/user/dhead/src/frameworks/UIKit/src | wc -l`,
        { timeoutMs: 600_000 },
      ),
    )
    if (sdk.code !== 0 || head.code !== 0 || Date.now() - t0 > TIMEBOX_MS) {
      await ctx.artifact('/tmp/eval-uikit-sdk.log', 'setup_sdk.log')
      ctx.skip(`could not fetch Darling sources within the ${TIMEBOX_MS / 60000} min time box (setup_sdk exit ${sdk.code}, HEAD clone exit ${head.code}, ${Math.round((Date.now() - t0) / 1000)} s)`)
      return
    }

    // 2. Build UIKit.framework + the app, install UIKit into the prefix.
    const build = await ctx.time('build_uikit', () =>
      box.sh(`rm -rf ${OUT} && bash ${SRC}/runtime/ios/scripts/build_uikit.sh /home/user/dt /home/user/dhead/src/frameworks/UIKit ${OUT} ${SRC}/runtime/ios/apps/uikit_tap.m > /tmp/eval-uikit-build.log 2>&1; cat /tmp/eval-uikit-build.log | grep -E 'uikit (compile|link)|Mach-O|FAIL' | head -10`, { timeoutMs: 900_000 }),
    )
    ctx.saveText('build_uikit.log', await box.readText('/tmp/eval-uikit-build.log').catch(() => ''))
    ctx.check('UIKit compiles with 0 failures', /uikit compile: \d+ files, \d+ ms, fail=0/.test(build.stdout), 'fail=0', (build.stdout.match(/uikit compile:.*/) || [null])[0])
    const f = await box.sh(`file ${OUT}/fw/UIKit.framework/Versions/A/UIKit ${OUT}/uikit_tap`)
    ctx.check('UIKit.framework is a Mach-O x86_64 dylib', /UIKit:\s+Mach-O 64-bit x86_64 dynamically linked shared library/.test(f.stdout), 'Mach-O dylib', f.stdout.split('\n')[0])
    ctx.check('uikit_tap is a Mach-O x86_64 executable', /uikit_tap:\s+Mach-O 64-bit x86_64 executable/.test(f.stdout), 'Mach-O executable', f.stdout.split('\n')[1])
    if (f.code !== 0 || !/uikit_tap:\s+Mach-O/.test(f.stdout)) return
    const inst = await ctx.time('install_uikit', () => box.sh(`bash ${SRC}/runtime/ios/scripts/install_uikit.sh ${OUT}/fw/UIKit.framework > /tmp/eval-uikit-install.log 2>&1; echo rc=$?; tail -3 /tmp/eval-uikit-install.log`, { timeoutMs: 300_000 }))
    ctx.check('install_uikit.sh puts UIKit in the prefix', /rc=0/.test(inst.stdout) && /UIKit/.test(inst.stdout), 'rc=0 + listing', inst.stdout.trim().slice(-300))
    const bun = await box.sh(`cd ${OUT} && rm -rf UikitTap.app && ${SRC}/runtime/scripts/mac-bundle uikit_tap dev.macbox.uikittap UikitTap.app "UIKit Tap"`)
    ctx.check('mac-bundle wraps uikit_tap into an .app', bun.code === 0, 0, bun.code)

    // 3. Drive it through macbox, as an agent would.
    await box.sh(`rm -rf ${STATE}`)
    const boot = await ctx.time('boot', () => macbox(box, '--backend darling boot', { env: ENV }))
    const ins = await macbox(box, `--backend darling install ${OUT}/UikitTap.app`, { env: ENV })
    const launch = await ctx.time('launch', () => macbox(box, '--backend darling launch dev.macbox.uikittap', { env: ENV }))
    ctx.check('macbox boot/install/launch exit 0', boot.code === 0 && ins.code === 0 && launch.code === 0, [0, 0, 0], [boot.code, ins.code, launch.code])
    const logPath = `${STATE}/apps/dev.macbox.uikittap.log`
    let appLog = ''
    for (let i = 0; i < 60 && !/uikit_tap: launched/.test(appLog); i++) {
      await sleep(500)
      appLog = await box.readText(logPath).catch(() => '')
    }
    ctx.check('app logged "uikit_tap: launched"', /uikit_tap: launched/.test(appLog), 'uikit_tap: launched', appLog.slice(0, 300))
    const display = await darlingDisplay(box, STATE)
    const win = display ? await findWindow(box, display, '', 5) : null // any window; geometry is informational
    if (win) ctx.note(`first window on ${display}: ${JSON.stringify(win)}`)
    await sleep(2500)
    const s0 = '/tmp/eval-uikit-0.png'
    await macbox(box, `--backend darling screenshot -o ${s0}`, { env: ENV })
    await ctx.artifact(s0, '01-launched.png')
    // The blue button's bounding box, found in the screenshot (not from frame arithmetic).
    const bb = (await box.sh(`convert ${s0} -fuzz 8% -fill black +opaque 'rgb(0,0,255)' -trim -format '%w %h %X %Y' info:`)).stdout.trim()
    const [w, h, x, y] = bb.split(/\s+/).map((v) => parseInt(v, 10))
    const found = w > 20 && h > 20 && w < 600
    ctx.check('blue "Tap me" button found in the screenshot', found, '~200x80 box', bb)
    if (!found) {
      ctx.saveText('app.log', appLog)
      await macbox(box, '--backend darling shutdown', { env: ENV })
      return
    }
    const cx = x + Math.floor(w / 2)
    const cy = y + Math.floor(h / 2)
    ctx.note(`button bbox ${w}x${h}+${x}+${y}; tapping (${cx}, ${cy})`)
    const shots = [s0]
    for (const i of [1, 2]) {
      const tp = await macbox(box, `--backend darling tap ${cx} ${cy}`, { env: ENV })
      ctx.check(`macbox tap ${i} exits 0`, tp.code === 0, 0, tp.code)
      await sleep(2000)
      const p = `/tmp/eval-uikit-${i}.png`
      await macbox(box, `--backend darling screenshot -o ${p}`, { env: ENV })
      await ctx.artifact(p, `0${i + 1}-after-tap-${i}.png`)
      shots.push(p)
    }
    // A tap outside the button must not count.
    await macbox(box, `--backend darling tap ${x + w + 40} ${y + h + 40}`, { env: ENV })
    await sleep(1500)
    appLog = await box.readText(logPath).catch(() => '')
    ctx.saveText('app.log', appLog)
    ctx.check('log has "TAP 1 received"', /uikit_tap: TAP 1 received/.test(appLog), 'TAP 1', (appLog.match(/TAP \d.*/g) || []).join(' | '))
    ctx.check('log has "TAP 2 received"', /uikit_tap: TAP 2 received/.test(appLog), 'TAP 2', (appLog.match(/TAP \d.*/g) || []).join(' | '))
    ctx.check('a tap outside the button is not counted (no TAP 3)', !/TAP 3/.test(appLog), 'no TAP 3', (appLog.match(/TAP \d/g) || []).length)
    const d1 = await pixelDiff(box, shots[0], shots[1])
    const d2 = await pixelDiff(box, shots[1], shots[2])
    ctx.check('label changed after tap 1 (> 300 px differ)', d1 > 300, '> 300', d1)
    ctx.check('label changed after tap 2 (> 50 px differ)', d2 > 50, '> 50', d2)
    ctx.mem = await box.memory()
    await macbox(box, '--backend darling terminate dev.macbox.uikittap', { env: ENV })
    const down = await macbox(box, '--backend darling shutdown', { env: ENV })
    ctx.check('macbox shutdown exits 0', down.code === 0, 0, down.code)
  },
}
