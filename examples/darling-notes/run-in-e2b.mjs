// Build + run the macbox Notes demo app inside a real E2B Linux sandbox (Darling), drive it, screenshot it.
import { Sandbox } from 'e2b'
import fs from 'fs'
import path from 'path'

const cfg = JSON.parse(fs.readFileSync(process.env.HOME + '/.e2b/config.json'))
process.env.E2B_API_KEY = cfg.projectApiKey
const REPO = process.env.REPO
const OUT = process.env.OUT
const SRC = process.env.SRC

function walk(dir, base = dir, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name)
    if (e.isDirectory()) walk(p, base, out)
    else if (e.isFile()) out.push([p, path.relative(base, p)])
  }
  return out
}

const sbx = await Sandbox.create('macbox-darling', { timeoutMs: 1_200_000 })
const t0 = Date.now()
const run = async (cmd, t = 600_000) => {
  const s = Date.now()
  try {
    const r = await sbx.commands.run(cmd, { timeoutMs: t })
    console.log(`$ ${cmd.slice(0, 120)}\n${(r.stdout + r.stderr).trim().slice(-1500)}\n[exit ${r.exitCode}, ${((Date.now() - s) / 1000).toFixed(1)}s]`)
    return r
  } catch (e) {
    console.log(`$ ${cmd.slice(0, 120)}\n[FAILED ${((Date.now() - s) / 1000).toFixed(1)}s] ${e.result ? (e.result.stdout + e.result.stderr).slice(-2500) : e.message}`)
    return null
  }
}
const shot = async (name) => {
  await run(`DISPLAY=:99 import -window root /tmp/${name}.png`, 60_000)
  const b = await sbx.files.read(`/tmp/${name}.png`, { format: 'bytes' })
  fs.writeFileSync(path.join(OUT, `${name}.png`), Buffer.from(b))
  console.log(`saved ${name}.png (${b.length} bytes)`)
}
try {
  for (const d of ['runtime/scripts', 'runtime/sdk', 'runtime/gui']) {
    for (const [abs, rel] of walk(path.join(REPO, d))) {
      if (rel.includes('screenshots/')) continue
      await sbx.files.write(`/home/user/mb/${d}/${rel}`, fs.readFileSync(abs))
    }
  }
  await sbx.files.write('/home/user/mb/NotesApp.m', fs.readFileSync(SRC))
  await run('chmod +x /home/user/mb/runtime/scripts/* /home/user/mb/runtime/gui/*.sh')
  await run('bash /home/user/mb/runtime/gui/setup-sandbox.sh > /tmp/setup.log 2>&1; tail -5 /tmp/setup.log')
  // 1. BUILD on Linux: clang-18 + ld64.lld against Darling's libraries (no Apple SDK)
  await run('cd /home/user/mb && time runtime/scripts/mac-cc -fobjc-arc -framework AppKit -framework Foundation -o NotesApp NotesApp.m && file NotesApp && runtime/scripts/mac-bundle NotesApp dev.macbox.notes NotesApp.app "macbox Notes" && find NotesApp.app -type f')
  // 2. RUN under Darling on a headless X display
  await run('cd /home/user/mb && timeout 120 bash runtime/gui/run-gui-app.sh -d :99 -t "macbox Notes" -l /tmp/notes.log /home/user/mb/NotesApp.app; echo rc=$?; cat /tmp/notes.log | tail -5', 200_000)
  await new Promise(r => setTimeout(r, 2000))
  await shot('notes-1-launched')
  // 3. USE it: type a note, click Add, type another, click Add
  const wid = (await run('DISPLAY=:99 xdotool search --name "macbox Notes" | head -1'))?.stdout.trim()
  const geo = (await run(`DISPLAY=:99 xdotool getwindowgeometry --shell ${wid}`))?.stdout || ''
  const X = +(/X=(\d+)/.exec(geo)?.[1] ?? 0), Y = +(/Y=(\d+)/.exec(geo)?.[1] ?? 0)
  // content view is 560x420, AppKit origin bottom-left: field at y=310..338 -> top-left y = 420-338 = 82
  const at = (x, yTop) => `DISPLAY=:99 xdotool mousemove ${X + x} ${Y + yTop} click 1`
  await run(`${at(190, 118)} && sleep 0.5 && DISPLAY=:99 xdotool type --delay 40 "Build the app on Linux" && sleep 0.3 && ${at(412, 118)} && sleep 1`)
  await run(`${at(190, 118)} && sleep 0.5 && DISPLAY=:99 xdotool type --delay 40 "Run it in an E2B sandbox" && sleep 0.3 && ${at(412, 118)} && sleep 1`)
  await run(`${at(190, 118)} && sleep 0.5 && DISPLAY=:99 xdotool type --delay 40 "Drive it with macbox" && sleep 0.3 && ${at(412, 118)} && sleep 1.5`)
  await shot('notes-2-after-adding')
  await run('tail -8 /tmp/notes.log; free -m | head -2; ps -eo rss,comm --sort=-rss | head -6')
  console.log(`TOTAL ${((Date.now() - t0) / 1000).toFixed(1)}s`)
} finally {
  await sbx.kill()
  console.log('sandbox killed')
}
