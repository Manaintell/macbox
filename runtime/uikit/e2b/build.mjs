// Builds the "macbox-uikit" E2B template: the macbox Darling runtime plus Darling's UIKit built
// from source with the macbox extension (touch input, UIScrollView, UINib/UIStoryboard, fonts,
// and the typical-app API: navigation, tables, text input, images, gestures, Auto Layout, alerts
// and controls; see ../README.md). verify.mjs does not need a rebuilt template: it copies this
// checkout into a fresh sandbox and rebuilds UIKit there in seconds.
//
//   cd runtime/uikit/e2b && npm install && node build.mjs [--no-cache] [--base macbox-darling]
//
// Without E2B_API_KEY in the environment, the key is read from ~/.e2b/config.json (projectApiKey).
// Base: the "macbox-darling" template (templates/e2b-darling: Ubuntu 24.04, Darling release debs,
// prefix created; 2 vCPU / 4 GB). This recipe adds, in order:
//   1. fonts-inter (SIL OFL 1.1) + runtime/uikit/fonts (fontconfig stand-in for "San Francisco")
//   2. runtime/uikit and runtime/gui at /opt/macbox/runtime
//   3. build-uikit.sh all as the sandbox user: pinned Darling tag + submodules for headers, pinned
//      Darling HEAD for UIKit, ~3 min on 2 vCPU; then the 1.9 GB of git checkouts are deleted and
//      only ~/uikit-out (headers ~190 MB, UIKit.framework, iOS-path stub) and the 2 MB UIKit test
//      sources (~/uikit-work/darling-uikit) stay
//   4. install-uikit.sh into the user's Darling prefix, the corecrypto fix, the iOS-simulator .tbd
//      SDK (tools/gen-sim-sdk.sh)
//   5. the same start command as macbox-darling (container booted in the snapshot)
// No Apple software is downloaded.
import { Template, waitForFile, defaultBuildLogger } from 'e2b'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
// MACBOX_REPO lets a copy of this file run from elsewhere (e.g. where node_modules lives).
const REPO = process.env.MACBOX_REPO || path.resolve(HERE, '..', '..', '..')
export const NAME = 'macbox-uikit'
export const CPU = 2
export const MEMORY_MB = 4096

export function uikitTemplate(base = 'macbox-darling') {
  return Template({ fileContextPath: REPO })
    .fromTemplate(base)
    .aptInstall(['fonts-inter', 'git', 'python3', 'xdotool', 'imagemagick'])
    // Explicit items: runtime/uikit/e2b (with its node_modules) must not be uploaded.
    .copyItems([
      ...['build-uikit.sh', 'build-app.sh', 'install-uikit.sh', 'run-uikit-app.sh', 'pins.env', 'submodules.lock']
        .map((f) => ({ src: `runtime/uikit/${f}`, dest: '/opt/macbox/runtime/uikit/', user: 'root' })),
      ...['ext', 'compat', 'apps', 'tools', 'tests', 'fonts']
        .map((d) => ({ src: `runtime/uikit/${d}`, dest: `/opt/macbox/runtime/uikit/${d}`, user: 'root' })),
      { src: 'runtime/gui', dest: '/opt/macbox/runtime/gui', user: 'root' },
    ])
    .runCmd([
      'set -eu',
      'chmod -R a+rX /opt/macbox',
      'find /opt/macbox/runtime -name "*.sh" -o -name "*.py" | xargs chmod 755',
      'bash /opt/macbox/runtime/uikit/fonts/install-fonts.sh',
      'ln -sf /opt/macbox/runtime/uikit/run-uikit-app.sh /usr/local/bin/macbox-run-uikit-app',
      'ln -sf /opt/macbox/runtime/uikit/build-app.sh /usr/local/bin/macbox-build-uikit-app',
      'ln -sf /opt/macbox/runtime/uikit/tools/macbox-sim-retag.py /usr/local/bin/macbox-sim-retag',
    ].join(' && '), { user: 'root' })
    .setUser('user')
    .setWorkdir('/home/user')
    .runCmd([
      'set -eu',
      's=$(date +%s)',
      '/opt/macbox/runtime/uikit/build-uikit.sh all > /tmp/build-uikit.log 2>&1 || { tail -40 /tmp/build-uikit.log; exit 1; }',
      'grep -E "build-uikit|sha256" /tmp/build-uikit.log',
      'grep -q "all done in" /tmp/build-uikit.log',
      'rm -rf /home/user/uikit-work/darling-sdk',
      'echo "uikit build+cleanup: $(( $(date +%s) - s )) s"',
      'du -sh /home/user/uikit-out /home/user/uikit-work',
      '/opt/macbox/runtime/uikit/install-uikit.sh',
      '/opt/macbox/runtime/gui/darling-fix-corecrypto.sh </dev/null',
      '/opt/macbox/runtime/uikit/tools/gen-sim-sdk.sh /home/user/uikit-out/sim-sdk',
      'cat /home/user/uikit-out/BUILDINFO',
      '{ timeout 60 /usr/bin/darling shutdown </dev/null >/dev/null 2>&1 || true; }',
      'sleep 2',
    ].join(' && '))
    .runCmd('rm -f /tmp/darling-ready /tmp/darling-boot-*.lock', { user: 'root' })
    .setStartCmd('/usr/local/bin/darling-boot', waitForFile('/tmp/darling-ready'))
}

function loadApiKey() {
  if (process.env.E2B_API_KEY) return
  const p = path.join(os.homedir(), '.e2b', 'config.json')
  const key = fs.existsSync(p) ? JSON.parse(fs.readFileSync(p, 'utf8')).projectApiKey : undefined
  if (!key) throw new Error('Set E2B_API_KEY or run `e2b auth login`')
  process.env.E2B_API_KEY = key
}

async function main() {
  const args = process.argv.slice(2)
  const bi = args.indexOf('--base')
  const base = bi >= 0 ? args[bi + 1] : 'macbox-darling'
  loadApiKey()
  const t0 = Date.now()
  console.log(`== building ${NAME} from ${base} (${CPU} vCPU, ${MEMORY_MB} MB)`)
  const info = await Template.build(uikitTemplate(base), NAME, {
    cpuCount: CPU, memoryMB: MEMORY_MB, skipCache: args.includes('--no-cache'),
    onBuildLogs: defaultBuildLogger({ minLevel: 'info' }),
  })
  console.log(`== built ${NAME} in ${((Date.now() - t0) / 1000).toFixed(1)} s: ${JSON.stringify(info)}`)
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  main().catch((e) => { console.error(e); process.exit(1) })
}
