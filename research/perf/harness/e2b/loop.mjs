import { Sandbox, runner, bg, here, track } from './lib.mjs'
import fs from 'fs'
const tpl = process.argv[2]
const sbx = await Sandbox.create(tpl, { timeoutMs: 1_800_000 })
track(sbx.sandboxId)
const run = runner(sbx, here + `loop-${tpl}.log`)
try {
  for (const f of ['src.tgz', 'bins.tgz', 'loop.sh']) await sbx.files.write('/tmp/' + f, fs.readFileSync(here + f))
  await run('mkdir -p ~/mb ~/bin && tar xzf /tmp/src.tgz -C ~/mb 2>/dev/null; tar xzf /tmp/bins.tgz -C ~/bin; cd ~/mb && mkdir -p /tmp/demo && runtime/scripts/mac-cc -fno-objc-arc -Wno-objc-root-class -framework AppKit -framework Foundation -framework CoreFoundation -o /tmp/demo/hello_appkit runtime/gui/demo/hello_appkit.m && runtime/scripts/mac-bundle /tmp/demo/hello_appkit dev.macbox.demo /tmp/demo/MacboxDemo.app x >/dev/null')
  await bg(sbx, run, 'apt', 'sudo DEBIAN_FRONTEND=noninteractive apt-get update -qq; sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq x11-apps >/dev/null 2>&1; which xwd', 600_000)
  await bg(sbx, run, 'lp', 'bash /tmp/loop.sh', 900_000)
  await run('cat /tmp/loop.tsv')
} finally { await Sandbox.kill(sbx.sandboxId); console.log('killed', sbx.sandboxId) }
