import { Sandbox, runner, bg, here, track } from './lib.mjs'
import fs from 'fs'
const sbx = await Sandbox.create(process.argv[2] || 'macbox-darling', { timeoutMs: 1_800_000 })
track(sbx.sandboxId)
const run = runner(sbx, here + 'followup.log')
try {
  for (const f of ['src.tgz', 'bins.tgz', 'followup.sh']) await sbx.files.write('/tmp/' + f, fs.readFileSync(here + f))
  await run('mkdir -p ~/mb ~/bin && tar xzf /tmp/src.tgz -C ~/mb 2>/dev/null; tar xzf /tmp/bins.tgz -C ~/bin; cd ~/mb && mkdir -p /tmp/demo && runtime/scripts/mac-cc -fno-objc-arc -Wno-objc-root-class -framework AppKit -framework Foundation -framework CoreFoundation -o /tmp/demo/hello_appkit runtime/gui/demo/hello_appkit.m && runtime/scripts/mac-bundle /tmp/demo/hello_appkit dev.macbox.demo /tmp/demo/MacboxDemo.app x >/dev/null; ls /tmp/demo')
  await bg(sbx, run, 'apt', 'sudo DEBIAN_FRONTEND=noninteractive apt-get update -qq; sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq strace linux-tools-generic >/dev/null 2>&1; ls /usr/lib/linux-tools/*/perf', 900_000)
  await bg(sbx, run, 'fu', 'bash /tmp/followup.sh', 900_000)
  await run('head -c 6000 /tmp/fu.log; echo; echo ====; grep -E "APPCPU|_ms=|TYPE|CLICK|XPERF" /tmp/fu.log')
} finally { await Sandbox.kill(sbx.sandboxId); console.log('killed', sbx.sandboxId) }
