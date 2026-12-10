// Builds the macbox Darling runtime as an E2B template.
//
//   cd templates/e2b-darling && npm install && E2B_API_KEY=... node build.mjs [--variant default|6g|all] [--no-cache]
//
// Without E2B_API_KEY in the environment, the key is read from ~/.e2b/config.json (projectApiKey),
// which `e2b auth login` writes.
//
// Variants:
//   default -> template "macbox-darling"     (2 vCPU, 4096 MB)  -- the macbox baseline
//   6g      -> template "macbox-darling-6g"  (4 vCPU, 6144 MB)
//   all     -> 6g first, then default (default is what agents use; it is overwritten last)
//
// Contents: Ubuntu 24.04 + Xvfb/X11 tools + clang/lld/llvm + Darling installed system-wide from
// upstream's release debs (pinned tag, SHA-256 checked). No Apple software is downloaded.
import { Template, waitForFile, defaultBuildLogger } from 'e2b'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))

// Pinned Darling release. The v0.1.20260608 zip unpacks to debs_20260609/ and its packages are
// versioned 0.1.20260609~noble (checked in E2B on 2026-12-10).
export const DARLING_TAG = 'v0.1.20260608'
export const DARLING_ZIP_URL =
  'https://github.com/darlinghq/darling/releases/download/v0.1.20260608/debs_20260608.zip'
export const DARLING_ZIP_SHA256 = '27469ef3932da2e91dd7fb34b70e3628a3e54b7af9fb5480051f44af35eca1fd'
export const DARLING_DEB_VERSION = '0.1.20260609~noble'

export const VARIANTS = {
  default: { name: 'macbox-darling', cpuCount: 2, memoryMB: 4096 },
  '6g': { name: 'macbox-darling-6g', cpuCount: 4, memoryMB: 6144 },
}

const APT = [
  'xvfb', 'x11-utils', 'xdotool', 'imagemagick',
  'clang', 'lld', 'llvm',
  'curl', 'unzip', 'ca-certificates', 'procps', 'file', 'util-linux',
]

export function darlingTemplate() {
  return Template({ fileContextPath: HERE })
    .fromUbuntuImage('24.04')
    .aptInstall(APT)
    // Darling, pinned and hash-checked. Any failure (download, hash, dpkg) fails the build.
    .runCmd([
      'set -eu',
      'rm -rf /tmp/darling-debs && mkdir -p /tmp/darling-debs && cd /tmp/darling-debs',
      `curl -fsSL --retry 3 -o debs.zip ${DARLING_ZIP_URL}`,
      `echo "${DARLING_ZIP_SHA256}  debs.zip" | sha256sum -c -`,
      'unzip -q debs.zip -d x',
      'apt-get update -qq',
      "DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends $(find /tmp/darling-debs/x -name '*.deb' | grep -v -E 'dbgsym|-dev_' | sort)",
      `test "$(dpkg-query -W -f='\${Version}' darling-core)" = "${DARLING_DEB_VERSION}"`,
      'cd / && rm -rf /tmp/darling-debs /var/lib/apt/lists/*',
      'test -u /usr/bin/darling',
      // lld ships ld64.lld only under the versioned LLVM dir on noble; expose it on PATH.
      'if ! command -v ld64.lld >/dev/null; then L=$(ls /usr/lib/llvm-*/bin/ld64.lld | sort -V | tail -1); ln -sf "$L" /usr/local/bin/ld64.lld; fi',
      'ld64.lld --version',
    ].join(' && '), { user: 'root' })
    .copy('files/darling', '/usr/local/bin/darling', { user: 'root', mode: 0o755 })
    .copy('files/darling-boot', '/usr/local/bin/darling-boot', { user: 'root', mode: 0o755 })
    .runCmd('chmod 755 /usr/local/bin/darling /usr/local/bin/darling-boot', { user: 'root' })
    // Create the Darling prefix at build time as the sandbox user, so a new sandbox never pays
    // for "Setting up a new Darling prefix" (about 4 s on 2 vCPU). Then stop the container: the
    // start command below boots it again for the snapshot.
    .setUser('user')
    .setWorkdir('/home/user')
    .runCmd([
      'set -eu',
      'test "$(command -v darling)" = /usr/local/bin/darling',
      's=$(date +%s%N)',
      'darling shell true </dev/null >/tmp/prefix-init.log 2>&1 || { cat /tmp/prefix-init.log; exit 1; }',
      'echo "prefix init: $(( ($(date +%s%N) - s) / 1000000 )) ms"',
      'darling shell sw_vers </dev/null',
      'darling shell uname -m </dev/null',
      '/usr/bin/darling shutdown',
      'sleep 2',
      '! pgrep -u user -f "^darlingserver" >/dev/null',
      'test -d /home/user/.darling/usr && test -d /home/user/.darling/System',
      'du -sh /home/user/.darling',
      'rm -f /tmp/prefix-init.log /tmp/darling-boot-*.log /tmp/darling-boot-*.lock',
    ].join(' && '))
    // Boot the container as part of the snapshot. waitForFile avoids calling darling in the ready
    // check (a check running as another user would create a second prefix).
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
  const vi = args.indexOf('--variant')
  const variant = vi >= 0 ? args[vi + 1] : 'all'
  const skipCache = args.includes('--no-cache')
  const order = variant === 'all' ? ['6g', 'default'] : [variant]
  for (const v of order) if (!VARIANTS[v]) throw new Error(`unknown variant ${v}`)
  loadApiKey()
  for (const v of order) {
    const { name, cpuCount, memoryMB } = VARIANTS[v]
    const t0 = Date.now()
    console.log(`== building ${name} (${cpuCount} vCPU, ${memoryMB} MB)${skipCache ? ' without cache' : ''}`)
    const info = await Template.build(darlingTemplate(), name, {
      cpuCount, memoryMB, skipCache,
      onBuildLogs: defaultBuildLogger({ minLevel: 'info' }),
    })
    console.log(`== built ${name} in ${((Date.now() - t0) / 1000).toFixed(1)} s: ${JSON.stringify(info)}`)
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  main().catch((e) => { console.error(e); process.exit(1) })
}
