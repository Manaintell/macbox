import { Sandbox, runner, bg, here, track } from './lib.mjs'
import fs from 'fs'
const tpl = process.argv[2] || 'macbox-darling-6g'
const t0 = Date.now()
const sbx = await Sandbox.create(tpl, { timeoutMs: 3_000_000 })
track(sbx.sandboxId)
console.log('created', sbx.sandboxId, (Date.now() - t0) / 1000)
const run = runner(sbx, here + 'build.log')
try {
  await run('uname -a; nproc; free -m | head -2; cat /etc/os-release | head -2; which python3 perf strace hyperfine xwd /usr/bin/time gcc cc; ls -l /usr/bin/darling /usr/local/bin/darling; stat -c "%A %U" /usr/bin/darling; ls /usr/libexec/darling/bin 2>/dev/null | head; cat /proc/cpuinfo | grep "model name" | head -1; df -h / | tail -1')
  await sbx.files.write('/tmp/src.tgz', fs.readFileSync(here + 'src.tgz'))
  await sbx.files.write('/tmp/harness.tgz', fs.readFileSync(here + 'harness.tgz'))
  await run('mkdir -p ~/mb ~/h && tar xzf /tmp/src.tgz -C ~/mb && tar xzf /tmp/harness.tgz -C ~/h && cp ~/h/perf_lib.rs ~/mb/crates/macbox-darling/examples/ && ls ~/mb ~/h')
  await bg(sbx, run, 'apt', 'sudo DEBIAN_FRONTEND=noninteractive apt-get update -qq; sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq build-essential pkg-config >/dev/null; echo apt done', 600_000)
  await bg(sbx, run, 'rustup', 'curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal 2>&1 | tail -2; ~/.cargo/bin/rustc -V', 600_000)
  await bg(sbx, run, 'fetch', 'cd ~/mb && ~/.cargo/bin/cargo fetch 2>&1 | tail -2; cd ~/h/xperf && ~/.cargo/bin/cargo fetch 2>&1 | tail -2', 600_000)
  await bg(sbx, run, 'build', 'cd ~/mb && s=$(date +%s.%N); ~/.cargo/bin/cargo build --release -p macbox-cli 2>&1 | tail -3; e=$(date +%s.%N); echo "cli_release_build_s=$(echo "$e - $s" | bc 2>/dev/null || python3 -c "print($e-$s)")"; s=$(date +%s.%N); ~/.cargo/bin/cargo build --release -p macbox-darling --example perf_lib 2>&1 | tail -3; e=$(date +%s.%N); echo "perf_lib_build_s=$(python3 -c "print($e-$s)" 2>/dev/null)"; cd ~/h/xperf && ~/.cargo/bin/cargo build --release 2>&1 | tail -3', 2_400_000, 10000)
  await run('ls -la ~/mb/target/release/macbox ~/mb/target/release/examples/perf_lib ~/h/xperf/target/release/xperf; cd /tmp && mkdir -p out && cp ~/mb/target/release/macbox ~/mb/target/release/examples/perf_lib ~/h/xperf/target/release/xperf out/ && strip out/* && tar czf bins.tgz -C out . && ls -la bins.tgz')
  const b = await sbx.files.read('/tmp/bins.tgz', { format: 'bytes' })
  fs.writeFileSync(here + 'bins.tgz', Buffer.from(b)); console.log('saved bins', b.length)
} finally {
  await Sandbox.kill(sbx.sandboxId); console.log('killed', sbx.sandboxId)
}
