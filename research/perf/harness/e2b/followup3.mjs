import { Sandbox, runner, bg, here, track } from './lib.mjs'
import fs from 'fs'
const sbx = await Sandbox.create('macbox-darling', { timeoutMs: 2_400_000 })
track(sbx.sandboxId); console.log('sandbox', sbx.sandboxId)
const run = runner(sbx, here + 'followup3.log')
try {
  for (const f of ['src.tgz', 'bins.tgz', 'followup3.sh', 'resources.py']) await sbx.files.write('/tmp/' + f, fs.readFileSync(here + f))
  await run('mkdir -p ~/mb ~/bin && tar xzf /tmp/src.tgz -C ~/mb 2>/dev/null; tar xzf /tmp/bins.tgz -C ~/bin; cd ~/mb && mkdir -p /tmp/demo && s=${EPOCHREALTIME/./}; runtime/scripts/mac-cc -fno-objc-arc -Wno-objc-root-class -framework AppKit -framework Foundation -framework CoreFoundation -o /tmp/demo/hello_appkit runtime/gui/demo/hello_appkit.m; e=${EPOCHREALTIME/./}; for i in 1 2 3; do s2=${EPOCHREALTIME/./}; runtime/scripts/mac-cc -fno-objc-arc -Wno-objc-root-class -framework AppKit -framework Foundation -framework CoreFoundation -o /tmp/demo/h2 runtime/gui/demo/hello_appkit.m; e2=${EPOCHREALTIME/./}; echo repeat_ms=$(( (e2-s2)/1000 )); done; echo cold_first_maccc_ms=$(( (e-s)/1000 )); runtime/scripts/mac-bundle /tmp/demo/hello_appkit dev.macbox.demo /tmp/demo/MacboxDemo.app x >/dev/null')
  await bg(sbx, run, 'f3', 'bash /tmp/followup3.sh', 2_000_000, 10000)
  await run('cd /tmp/res3 && tar czf /tmp/res3.tgz . && ls')
  const b = await sbx.files.read('/tmp/res3.tgz', { format: 'bytes' }); fs.writeFileSync(here + 'res3.tgz', Buffer.from(b))
} finally { await Sandbox.kill(sbx.sandboxId); console.log('killed', sbx.sandboxId) }
