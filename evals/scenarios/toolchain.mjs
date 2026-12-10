// toolchain: the clean-room macOS x86_64 toolchain (mac-cc) builds the darwin-bins tests on Linux
// and they run correctly under Darling.
// SPDX-License-Identifier: MIT OR Apache-2.0
import { SRC } from '../lib/common.mjs'

export default {
  name: 'toolchain',
  description: 'runtime/tests/darwin-bins/run_tests.sh: mac-cc builds C/ObjC/AppKit test programs on Linux, they run under Darling, all checks pass (17 at the time of writing; at least 17 required).',
  async run(ctx) {
    const box = ctx.box
    const r = await ctx.time('run_tests', () =>
      box.sh(
        `cd ${SRC} && rm -rf /tmp/eval-darwin-bins && env -u DISPLAY BUILD_DIR=/tmp/eval-darwin-bins MACBOX_SCREENSHOT=1 bash runtime/tests/darwin-bins/run_tests.sh </dev/null > /tmp/eval-toolchain.log 2>&1; echo rc=$?`,
        { timeoutMs: 900_000 },
      ),
    )
    const log = await box.readText('/tmp/eval-toolchain.log').catch(() => '')
    ctx.saveText('run_tests.log', log)
    const rc = parseInt((r.stdout.match(/rc=(\d+)/) || [])[1], 10)
    const m = log.match(/pass=(\d+) fail=(\d+) skip=(\d+)/)
    const [pass, fail, skip] = m ? [+m[1], +m[2], +m[3]] : [null, null, null]
    const results = (log.split('=== summary')[1] || '').split('\n').filter((l) => /^(PASS|FAIL|SKIP) /.test(l))
    ctx.check('run_tests.sh exit status 0', rc === 0, 0, rc)
    ctx.check('all checks pass (>= 17)', pass >= 17 && fail === 0, 'pass>=17 fail=0', m ? `pass=${pass} fail=${fail} skip=${skip}` : 'no summary line')
    ctx.check('no skipped checks', skip === 0, 0, skip)
    ctx.note(`summary: ${results.join('; ')}`)
    const shot = (await box.sh(`ls /tmp/eval-darwin-bins/*.png 2>/dev/null | head -1`)).stdout.trim()
    if (shot) await ctx.artifact(shot, 'appkit_window.png')
    ctx.mem = await box.memory()
  },
}
