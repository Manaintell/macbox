import { Sandbox, runner, bg, here, track } from './lib.mjs'
import fs from 'fs'
const tpl = process.argv[2] || 'macbox-darling'
const N = +(process.argv[3] || 20), W = +(process.argv[4] || 2)
const tag = `${tpl}-n${N}`
const logf = here + `run-${tag}.log`; fs.writeFileSync(logf, '')
const res = { template: tpl, runs: N, warmup: W, client: {} }
const t0 = Date.now()
const sbx = await Sandbox.create(tpl, { timeoutMs: 3_600_000 })
res.client.sandbox_create_ms = Date.now() - t0
track(sbx.sandboxId); res.sandbox_id = sbx.sandboxId
console.log('created', sbx.sandboxId, res.client.sandbox_create_ms)
const run = runner(sbx, logf)
const ids = [sbx.sandboxId]
try {
  // client-side commands.run round trip (no-op), N runs
  const rt = []
  for (let i = 0; i < N + W; i++) { const s = performance.now(); await sbx.commands.run('true'); if (i >= W) rt.push(performance.now() - s) }
  res.client.commands_run_noop_ms = rt
  await run('nproc; free -m | head -2; uname -r; grep -m1 "model name" /proc/cpuinfo; cat /proc/loadavg')
  for (const f of ['src.tgz', 'bins.tgz', 'harness.tgz']) await sbx.files.write('/tmp/' + f, fs.readFileSync(here + f))
  await run('mkdir -p ~/mb ~/h ~/bin && tar xzf /tmp/src.tgz -C ~/mb 2>/dev/null; tar xzf /tmp/harness.tgz -C ~/h 2>/dev/null; tar xzf /tmp/bins.tgz -C ~/bin; chmod +x ~/h/*.sh ~/h/*.py; ls ~/bin ~/h')
  await bg(sbx, run, 'apt', 'sudo DEBIAN_FRONTEND=noninteractive apt-get update -qq; sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq x11-apps strace time >/dev/null; sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq linux-tools-generic >/dev/null 2>&1; ls /usr/lib/linux-tools/*/perf; which xwd strace', 900_000)
  await run('P=$(ls /usr/lib/linux-tools/*/perf | head -1); sudo sysctl -w kernel.perf_event_paranoid=-1; $P stat -e task-clock -- true 2>&1 | tail -6')
  // build the demo app
  await run('cd ~/mb && mkdir -p /tmp/demo && s=${EPOCHREALTIME/./}; runtime/scripts/mac-cc -fno-objc-arc -Wno-objc-root-class -framework AppKit -framework Foundation -framework CoreFoundation -o /tmp/demo/hello_appkit runtime/gui/demo/hello_appkit.m && runtime/scripts/mac-bundle /tmp/demo/hello_appkit dev.macbox.demo /tmp/demo/MacboxDemo.app "macbox demo" >/dev/null; e=${EPOCHREALTIME/./}; echo build_demo_ms=$(( (e-s)/1000 )); ls -la /tmp/demo')
  // cold start to first screenshot (inside sandbox)
  await sbx.files.write('/tmp/coldstart.sh', `#!/bin/bash
MB=~/bin/macbox; L=/tmp/macbox-darling-$(id -u)/apps/dev.macbox.demo.log
s=\${EPOCHREALTIME/./}
$MB --backend darling boot >/dev/null && b=\${EPOCHREALTIME/./} &&
$MB --backend darling install /tmp/demo/MacboxDemo.app >/dev/null && i=\${EPOCHREALTIME/./} &&
$MB --backend darling launch dev.macbox.demo >/dev/null && l=\${EPOCHREALTIME/./}
until grep -q window-shown $L 2>/dev/null; do sleep 0.01; done; w=\${EPOCHREALTIME/./}
$MB --backend darling screenshot -o /tmp/cold.png >/dev/null; e=\${EPOCHREALTIME/./}
echo "{\\"boot\\":$(( (b-s) ))e-3,\\"install\\":$(( (i-b) ))e-3,\\"launch\\":$(( (l-i) ))e-3,\\"window\\":$(( (w-l) ))e-3,\\"screenshot\\":$(( (e-w) ))e-3,\\"total\\":$(( (e-s) ))e-3}"
`)
  let s = Date.now()
  const cs = await run('bash /tmp/coldstart.sh')
  res.client.coldstart_after_create_client_ms = Date.now() - s
  res.coldstart_inside = cs.out.trim().split('\n').pop()
  await run('~/bin/macbox --backend darling terminate dev.macbox.demo; ~/bin/macbox --backend darling shutdown')
  // 1. CLI ladder
  await bg(sbx, run, 'cli', `bash ~/h/bench_cli.sh ~/bin/macbox /tmp/demo/MacboxDemo.app ${N} ${W} /tmp/out; cat /tmp/out/errors.txt 2>/dev/null | head -20; cat /tmp/out/last_click.txt /tmp/out/click_count.txt`, 3_000_000, 10000)
  // 2. MCP
  await bg(sbx, run, 'mcp', `python3 ~/h/mcp_drive.py ~/bin/macbox ${N} ${W} /tmp/out/mcp.json`, 900_000)
  // 3. profile, resources, xperf, mac-cc
  await bg(sbx, run, 'prof', `bash ~/h/profile.sh ~/bin/macbox ~/mb ~/h /tmp/out ${N}; cat /tmp/out/xperf_type_last_click.txt; grep -E "PASS|FAIL|ok|summary" /tmp/out/darwin_bins_run1.log | tail -8`, 3_000_000, 10000)
  await run('~/bin/macbox --backend darling terminate dev.macbox.demo; ~/bin/macbox --backend darling shutdown; pkill Xvfb; sleep 1; pgrep -a Xvfb; true')
  // 4. library in-process and detached
  await bg(sbx, run, 'lib_inproc', `cd /tmp && ~/bin/perf_lib /tmp/demo/MacboxDemo.app dev.macbox.demo hello_appkit ${N} ${W} inproc /tmp/out/lib_inproc.json 2>&1 | tail -5`, 3_000_000, 10000)
  await bg(sbx, run, 'lib_detached', `cd /tmp && ~/bin/perf_lib /tmp/demo/MacboxDemo.app dev.macbox.demo hello_appkit ${N} ${W} detached /tmp/out/lib_detached.json 2>&1 | tail -5`, 3_000_000, 10000)
  await run(`python3 -c "import json;d=json.load(open('/tmp/out/lib_inproc.json'));print(d['notes'])"; python3 -c "import json;d=json.load(open('/tmp/out/lib_detached.json'));print(d['notes'])"`)
  // 5. macbox bench (detached session)
  await bg(sbx, run, 'mbbench', `cd /tmp && ~/bin/macbox --backend darling boot && ~/bin/macbox --backend darling install /tmp/demo/MacboxDemo.app && ~/bin/macbox --backend darling launch dev.macbox.demo && sleep 3 && ~/bin/macbox --backend darling bench --runs ${N} --warmup ${W} --artifact /tmp/demo/MacboxDemo.app --bundle-id dev.macbox.demo --tap 550,507 --out /tmp/out/macbox_bench.json 2>&1 | tail -30; ~/bin/macbox --backend darling shutdown`, 3_000_000, 10000)
  // 6. Xvfb -fbdir prototype
  await bg(sbx, run, 'fbdir', `mkdir -p /dev/shm/fb; Xvfb :70 -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM -fbdir /dev/shm/fb >/tmp/xvfb70.log 2>&1 & sleep 1
export MACBOX_DARLING_DISPLAY=:70 MACBOX_DARLING_STATE=/tmp/mbfb
~/bin/macbox --backend darling boot && ~/bin/macbox --backend darling install /tmp/demo/MacboxDemo.app && ~/bin/macbox --backend darling launch dev.macbox.demo
until grep -q window-shown /tmp/mbfb/apps/dev.macbox.demo.log; do sleep 0.05; done; sleep 2
ls -la /dev/shm/fb; DISPLAY=:70 ~/bin/xperf capture ${N} /tmp/out/xperf_capture_fbdisplay.json; ~/bin/xperf fb /dev/shm/fb/Xvfb_screen0 ${N} /tmp/out/xperf_fb.json
DISPLAY=:70 import -window root /tmp/out/fb_import.png; ~/bin/macbox --backend darling terminate dev.macbox.demo; ~/bin/macbox --backend darling shutdown; kill %1`, 900_000)
  await run('cd /tmp/out && cp /tmp/cold.png . ; ls -la; tar czf /tmp/out.tgz -C /tmp out')
  const b = await sbx.files.read('/tmp/out.tgz', { format: 'bytes' })
  fs.writeFileSync(here + `out-${tag}.tgz`, Buffer.from(b))
  // 7. pause / resume with the app running
  await run('~/bin/macbox --backend darling boot >/dev/null && ~/bin/macbox --backend darling launch dev.macbox.demo >/dev/null; sleep 3; ~/bin/macbox --backend darling --json status')
  res.pause = []
  for (let k = 0; k < 5; k++) {
    let s = performance.now(); await sbx.pause(); const p = performance.now() - s
    s = performance.now(); const sb2 = await Sandbox.connect(sbx.sandboxId, { timeoutMs: 3_600_000 }); const c = performance.now() - s
    s = performance.now(); const r = await sb2.commands.run('s=${EPOCHREALTIME/./}; ~/bin/macbox --backend darling screenshot -o /tmp/after.png >/dev/null && ~/bin/macbox --backend darling tap 550 507 >/dev/null; e=${EPOCHREALTIME/./}; echo $(( (e-s)/1000 )); grep -c button-click /tmp/macbox-darling-$(id -u)/apps/dev.macbox.demo.log; ls -l /tmp/after.png | cut -d" " -f5')
    const f = performance.now() - s
    res.pause.push({ pause_ms: p, connect_resume_ms: c, first_shot_tap_client_ms: f, out: r.stdout.trim() })
    console.log('pause/resume', res.pause[k])
  }
  // fork (best effort)
  try {
    let s = performance.now(); const forks = await sbx.fork({ count: 1 }); const fk = performance.now() - s
    const f0 = forks[0]
    if (f0 instanceof Error) { res.fork = { error: String(f0) } } else {
      ids.push(f0.sandboxId); track(f0.sandboxId)
      s = performance.now(); const r = await f0.commands.run('~/bin/macbox --backend darling screenshot -o /tmp/f.png >/dev/null && ls -l /tmp/f.png | cut -d" " -f5; pgrep -c Xvfb; pgrep -fc hello_appkit')
      res.fork = { fork_ms: fk, first_cmd_ms: performance.now() - s, out: r.stdout.trim() }
    }
  } catch (e) { res.fork = { error: String(e.message || e) } }
  console.log('fork', res.fork)
} catch (e) { console.log('ERROR', e); res.error = String(e) }
finally {
  fs.writeFileSync(here + `client-${tag}.json`, JSON.stringify(res, null, 1))
  for (const id of ids) { try { await Sandbox.kill(id); console.log('killed', id) } catch (e) { console.log('kill failed', id, e.message) } }
}
