// usage: node run.mjs <name> <cmdsfile> [new]   -- name selects sandbox (ids in ids/<name>.txt)
// commands separated by "\n---\n"; prefix "@T=secs " timeout, "@R " root, "@BG " background
// env: TPL template for new; UPLOAD=local=remote,...; DOWNLOAD=remote=local,...
import { Sandbox } from 'e2b'
import fs from 'fs'
process.env.E2B_API_KEY = JSON.parse(fs.readFileSync(process.env.HOME + '/.e2b/config.json')).projectApiKey
const dir = new URL('.', import.meta.url).pathname
const name = process.argv[2]
fs.mkdirSync(dir + 'ids', { recursive: true })
const idf = dir + 'ids/' + name + '.txt'
const TPL = process.env.TPL || 'macbox-darling-6g'
let sbx
if (process.argv[4] === 'new' || !fs.existsSync(idf)) {
  const s = Date.now()
  sbx = await Sandbox.create(TPL, { timeoutMs: 3_600_000, metadata: { owner: 'macbox-swiftui-app' } })
  fs.writeFileSync(idf, sbx.sandboxId); fs.appendFileSync(dir + 'ids/ALL.txt', sbx.sandboxId + ' ' + name + ' ' + TPL + '\n')
  console.log('CREATED', TPL, sbx.sandboxId, ((Date.now() - s) / 1000).toFixed(1) + 's')
} else { sbx = await Sandbox.connect(fs.readFileSync(idf, 'utf8').trim()); await sbx.setTimeout(3_600_000) }
for (const f of (process.env.UPLOAD || '').split(',').filter(Boolean)) { const [l, r] = f.split('='); await sbx.files.write(r, fs.readFileSync(l)); console.log('uploaded', r) }
const cmds = process.argv[3] ? fs.readFileSync(process.argv[3], 'utf8').split('\n---\n').map(s => s.trim()).filter(Boolean) : []
for (let c of cmds) {
  let t = 300, user = 'user', bg = false; let m
  while ((m = c.match(/^@(T=(\d+)|R|BG)\s+/))) { if (m[2]) t = +m[2]; else if (m[1] === 'R') user = 'root'; else bg = true; c = c.slice(m[0].length) }
  const s = Date.now()
  if (bg) { await sbx.commands.run(c, { background: true, user, timeoutMs: 0 }); console.log(`$ [bg] ${c.slice(0, 200)}`); continue }
  try { const r = await sbx.commands.run(c, { timeoutMs: t * 1000, user }); console.log(`$ ${c.slice(0, 200)}\n${(r.stdout + r.stderr).slice(-(+process.env.MAXOUT || 6000))}\n[exit ${r.exitCode}, ${((Date.now() - s) / 1000).toFixed(1)}s]`) }
  catch (e) { console.log(`$ ${c.slice(0, 200)}\n[FAILED ${((Date.now() - s) / 1000).toFixed(1)}s] ${e.result ? (e.result.stdout + e.result.stderr).slice(-(+process.env.MAXOUT || 6000)) : e.message}`) }
}
for (const f of (process.env.DOWNLOAD || '').split(',').filter(Boolean)) { const [r, l] = f.split('='); try { const b = await sbx.files.read(r, { format: 'bytes' }); fs.writeFileSync(l, Buffer.from(b)); console.log('downloaded', l, b.length) } catch (e) { console.log('download fail', r, e.message) } }
process.exit(0)
