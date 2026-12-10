import { Sandbox } from 'e2b'
import fs from 'fs'
const cfg = JSON.parse(fs.readFileSync(process.env.HOME + '/.e2b/config.json'))
process.env.E2B_API_KEY = cfg.projectApiKey
export { Sandbox }
export const here = new URL('.', import.meta.url).pathname
export function track(id) { fs.appendFileSync(here + 'sandbox-ids.txt', id + '\n') }
export function runner(sbx, logf) {
  return async (cmd, t = 300_000, opts = {}) => {
    const s = Date.now(); let out, code
    try { const r = await sbx.commands.run(cmd, { timeoutMs: t, ...opts }); out = r.stdout + r.stderr; code = r.exitCode }
    catch (e) { out = e.result ? (e.result.stdout + e.result.stderr) : String(e.message); code = e.result ? e.result.exitCode : 'ERR' }
    const line = `$ ${cmd.slice(0, 300)}\n${out.slice(-5000)}\n[exit ${code}, ${((Date.now() - s) / 1000).toFixed(2)}s]`
    console.log(line); if (logf) fs.appendFileSync(logf, line + '\n')
    return { out, code }
  }
}
// detached long job with polling
export async function bg(sbx, run, name, cmd, maxMs, pollMs = 5000) {
  await sbx.files.write(`/tmp/${name}.sh`, `#!/bin/bash\n${cmd}\necho $? > /tmp/${name}.rc\n`)
  await run(`chmod +x /tmp/${name}.sh; rm -f /tmp/${name}.rc; nohup setsid /tmp/${name}.sh </dev/null >/tmp/${name}.log 2>&1 &\necho started ${name}`)
  const t0 = Date.now()
  while (Date.now() - t0 < maxMs) {
    await new Promise(r => setTimeout(r, pollMs))
    const r = await sbx.commands.run(`cat /tmp/${name}.rc 2>/dev/null || true`, { timeoutMs: 30_000 }).catch(() => ({ stdout: '' }))
    if (/^\d+/.test(r.stdout.trim())) break
  }
  const r = await run(`echo "rc=$(cat /tmp/${name}.rc 2>/dev/null || echo TIMEOUT)"; tail -c 5000 /tmp/${name}.log`, 60_000)
  console.log(`[${name}] wall ${((Date.now() - t0) / 1000).toFixed(1)}s`)
  return r.out
}
