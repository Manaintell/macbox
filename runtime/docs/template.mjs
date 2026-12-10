import { Sandbox, Template } from 'e2b'
import fs from 'fs'
const cfg = JSON.parse(fs.readFileSync(process.env.HOME + '/.e2b/config.json'))
process.env.E2B_API_KEY = cfg.projectApiKey
// kill leftover spike sandbox
try { const old = fs.readFileSync('spike-id.txt', 'utf8').trim(); await Sandbox.kill(old); console.log('killed', old) } catch (e) { console.log('kill old:', e.message) }
const DEBS = 'https://github.com/darlinghq/darling/releases/download/v0.1.20260608/debs_20260608.zip'
const t = Template()
  .fromUbuntuImage('24.04')
  .aptInstall(['curl', 'unzip', 'ca-certificates', 'xvfb', 'x11-utils', 'imagemagick', 'procps', 'file', 'clang', 'lld', 'llvm'])
  .runCmd(`cd /tmp && curl -sSL -o debs.zip ${DEBS} && unzip -q debs.zip -d debs && apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq $(find /tmp/debs -name '*.deb' | grep -v -E 'dbgsym|-dev_' ) && rm -rf /tmp/debs /tmp/debs.zip && darling --help >/dev/null 2>&1; true`, { user: 'root' })
const info = await Template.build(t, { alias: 'macbox-darling', cpuCount: 2, memoryMB: 4096,
  onBuildLogs: (l) => { const s = String(l.message ?? l); if (/error|E:|Setting up darling|Step|built/i.test(s)) console.log(s.slice(0, 200)) } })
console.log('BUILT', JSON.stringify(info).slice(0, 300))
