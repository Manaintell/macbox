// Builds the macbox E2B template FROM docker/Dockerfile (the one production image), with E2B's
// remote builder: no local Docker, no registry.
//
//   cd templates/e2b && npm install && node build.mjs [--variant default|6g|all] [--no-cache] [--dry-run] [--git REF]
//
// The build context is the working tree by default. --git REF builds from `git archive REF`
// instead (reproducible, ignores uncommitted edits elsewhere in the repo), with the image
// packaging files (docker/, templates/e2b-darling/files/, scripts/install-runtime-extras.sh) still
// taken from the working tree.
//
// E2B_API_KEY comes from the environment, else from ~/.e2b/config.json (projectApiKey), which
// `e2b auth login` writes.
//
// Variants:
//   6g      -> "macbox-6g"  (4 vCPU, 6144 MB)
//   default -> "macbox"     (2 vCPU, 4096 MB)  the baseline agents use
//   all     -> 6g first (more CPUs for the Rust build), then default, which reuses its layers.
//
// On top of the Dockerfile, the E2B template:
//   * asserts that the Darling prefix was created during the build (docker/darling-preinit.sh;
//     E2B's builder runs in a Firecracker VM where Darling can mount its overlay), and
//   * asserts that the optional Darling runtime pieces and the desktop are installed at the
//     paths macbox discovers (scripts/install-runtime-extras.sh, run by the Dockerfile), and
//   * replaces the image's ENTRYPOINT/CMD with /usr/local/bin/macbox-sandbox-boot as the start
//     command: the Mac-style desktop on :99 (runtime/desktop), then the Darling container for
//     `macbox` (DARLING_BOOT_USER, set in the Dockerfile), so every sandbox resumes from a
//     snapshot with both running. DISPLAY and MACBOX_DARLING_DISPLAY are :99, so
//     `macbox --backend darling` and `macbox view` use that screen.
import { Template, waitForFile, defaultBuildLogger } from 'e2b'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { execFileSync } from 'node:child_process'

const HERE = path.dirname(fileURLToPath(import.meta.url))
export const REPO = path.resolve(HERE, '..', '..')
export const DOCKERFILE = path.join(REPO, 'docker', 'Dockerfile')

export const VARIANTS = {
  default: { name: 'macbox', cpuCount: 2, memoryMB: 4096 },
  '6g': { name: 'macbox-6g', cpuCount: 4, memoryMB: 6144 },
}

// Upload only what the Dockerfile COPYs, never build output or Apple files
// (mirrors docker/Dockerfile.dockerignore; E2B reads only <context>/.dockerignore).
const IGNORE = [
  '**/target', '.git', '.cargo-home', '.claude', '**/node_modules',
  '**/*.xip', '**/*.ipsw', '**/*.p12', '**/*.p8', '**/*.mobileprovision', '**/*.xtoolsdk',
  '**/MacOSX*.sdk.tar.*', '**/darwin.artifactbundle', 'sdk/', 'vm/',
  'examples/**/xtool', 'examples/**/.build', '**/screenshots',
]

// A clean build context from `git archive REF`, plus the packaging files from the working tree.
export function gitContext(ref) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'macbox-e2b-ctx-'))
  const tar = path.join(dir, '..', `${path.basename(dir)}.tar`)
  execFileSync('git', ['-C', REPO, 'archive', '--format=tar', '-o', tar, ref])
  execFileSync('tar', ['-xf', tar, '-C', dir])
  fs.rmSync(tar)
  for (const p of ['docker', 'templates/e2b-darling/files', 'scripts/install-runtime-extras.sh']) {
    fs.rmSync(path.join(dir, p), { recursive: true, force: true })
    fs.cpSync(path.join(REPO, p), path.join(dir, p), { recursive: true })
  }
  return dir
}

export function macboxTemplate(context = REPO) {
  return Template({ fileContextPath: context, fileIgnorePatterns: IGNORE })
    .fromDockerfile(path.join(context, 'docker', 'Dockerfile'))
    .runCmd([
      'cat /etc/macbox-darling',
      'grep -q "^prefix=prebuilt" /etc/macbox-darling',
      'test -d "$HOME/.darling/usr"',
      'S=/usr/local/share',
      'test -f $S/macbox/inspector/libmacbox_inspector.dylib',
      'test -f $S/macbox/assets/libmacbox_assets.dylib',
      'test -f $S/macbox/compat2/libMacboxCompat2.dylib',
      'test -x $S/macbox/bin/car-extract',
      'test -f $S/macbox/fidelity/MacboxTheme.backend/Contents/MacOS/MacboxTheme',
      'test -f $S/macbox-fonts/lib/libmacbox-fonts.dylib',
      'test -x $S/macbox-fonts/register-app-fonts.sh',
      'test -x $S/macbox/runtime/desktop/start-desktop.sh',
      'fc-match "San Francisco"',
      'id -un',
    ].join(' && '))
    // Measured: setEnvs alone left DISPLAY empty in sandbox commands (commands.run, bash -l), so
    // the display also goes into /etc/profile.d.
    .setEnvs({ DISPLAY: ':99', MACBOX_DARLING_DISPLAY: ':99', MACBOX_DESKTOP: 'mac' })
    .runCmd("printf '%s\\n' '# macbox E2B template: the sandbox screen (desktop on :99, see templates/e2b/README.md)' "
      + "'export DISPLAY=${DISPLAY:-:99} MACBOX_DARLING_DISPLAY=${MACBOX_DARLING_DISPLAY-:99}' "
      + "> /etc/profile.d/macbox-display.sh", { user: 'root' })
    .setStartCmd('/usr/local/bin/macbox-sandbox-boot', waitForFile('/tmp/darling-ready'))
}

export function loadApiKey() {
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
  const gi = args.indexOf('--git')
  const context = gi >= 0 ? gitContext(args[gi + 1]) : REPO
  if (gi >= 0) console.log(`build context: git archive ${args[gi + 1]} (+ working-tree docker/, templates/e2b-darling/files/) in ${context}`)
  const tpl = macboxTemplate(context) // parses the Dockerfile; throws on constructs E2B cannot build
  if (args.includes('--dry-run')) {
    console.log(`Dockerfile ${path.relative(REPO, DOCKERFILE)} converts cleanly for E2B.`)
    return
  }
  loadApiKey()
  for (const v of order) {
    const { name, cpuCount, memoryMB } = VARIANTS[v]
    const t0 = Date.now()
    console.log(`== building ${name} (${cpuCount} vCPU, ${memoryMB} MB)${skipCache ? ' without cache' : ''}`)
    const info = await Template.build(tpl, name, {
      cpuCount, memoryMB, skipCache,
      onBuildLogs: defaultBuildLogger({ minLevel: 'info' }),
    })
    console.log(`== built ${name} in ${((Date.now() - t0) / 1000).toFixed(1)} s: ${JSON.stringify(info)}`)
  }
  if (context !== REPO) fs.rmSync(context, { recursive: true, force: true })
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  main().catch((e) => { console.error(e); process.exit(1) })
}
