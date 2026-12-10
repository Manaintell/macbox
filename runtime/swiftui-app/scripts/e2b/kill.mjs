// node kill.mjs [name|all]  -- kills only sandboxes recorded in ids/
import { Sandbox } from 'e2b'
import fs from 'fs'
process.env.E2B_API_KEY = JSON.parse(fs.readFileSync(process.env.HOME + '/.e2b/config.json')).projectApiKey
const dir = new URL('.', import.meta.url).pathname + 'ids/'
const which = process.argv[2] || 'all'
for (const f of fs.readdirSync(dir).filter(f => f.endsWith('.txt') && f !== 'ALL.txt')) {
  const n = f.slice(0, -4); if (which !== 'all' && which !== n) continue
  const id = fs.readFileSync(dir + f, 'utf8').trim()
  try { console.log('kill', n, id, await Sandbox.kill(id)) } catch (e) { console.log('kill fail', n, id, e.message) }
  fs.unlinkSync(dir + f)
}
