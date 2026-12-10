# vphone-ios-runner

vphone-ios-runner (MIT) is a CI harness on top of vphone-linux. It boots an emulated iOS 26.6.2 iPhone17,3 under QEMU TCG inside a Docker or Podman container, with no KVM and no GPU (Mesa lavapipe does the rendering). It controls the guest through vphoned, an HTTP/1.1 server on vsock port 1339 in the guest (POST /v1/rpc JSON-RPC, GET /v1/health, PUT /v1/files/content?path=). It installs a patched Xcode developer disk image (DDI) into /var/jb/Developer so testmanagerd can run, installs a fixed-up WebDriverAgent, launches WDA through FrontBoard with script.eval, and reaches WDA's port 8100 through QEMU slirp hostfwd tcp:127.0.0.1:8100-:8100. Observation and control in the tests (screenshot, tap, type, swipe/drag, UI elements) go through WDA's WebDriver HTTP API, not vphoned. vphoned is used for installing apps, uploading files, unlock, launchd services, processes, crash logs and location.

## Facts

- **license**: MIT License, 'Copyright (c) 2026 vphone-ios-runner contributors'. README: 'Licence: MIT (this repository's code and docs only)'. It credits vphone-linux as MIT. The repo has a legal warning that Apple's terms may not allow running iOS or the DDI outside Apple hardware; never publish the VM, DDI or WDA build.  
  _source: LICENSE:1-3; README.md:12-16,86,92_
- **docker invocation**: docker run --rm --device /dev/vhost-vsock --shm-size=12g --security-opt seccomp=unconfined -e CID=3 -e SMP=8 -e RUN_HOST=... -e SKIP_EXPECTED=large-dom -v "$VPHONE_STORE":/data:ro -v "$PWD/tests":/tests -v "$PWD/job":/tmp/vphone-job vphone-ci node /tests/the-internet-wda.mjs "$only"  
  _source: .github/workflows/vphone-wda.yml:33-40_
- **docker resources rationale**: --device /dev/vhost-vsock is QEMU's vsock to vphoned. seccomp=unconfined is needed because Docker's default profile refuses socket(AF_VSOCK) (EPERM); a profile that only adds address family 40 also works. --shm-size=12g holds the guest RAM (MEM defaults to 8G). Host needs: 16+ vCPU, 32 GB RAM, the vhost_vsock module, Ubuntu >= 25.04 (26.04 used), at least 8 fast threads, no GPU, no KVM.  
  _source: docs/02-from-scratch.md:24-26,202-205; .github/workflows/vphone-wda.yml:2-6; docs/05-pitfalls.md:66_
- **container user/mounts**: The image user is vphone, uid 1001 (ubuntu:26.04 already has uid 1000), so the job and test directories need chmod 777. Mounts: store at /data (ro; /data/vm plus /data/wda.xctestconfiguration), tests at /tests, job dir at /tmp/vphone-job. ENTRYPOINT is /home/vphone/ci/vphone-ci-run.sh. ENV VPHONE=/home/vphone/vphone-linux, VK_DRIVER_FILES=/opt/lvp-26.0.8/lvp_icd.json.  
  _source: ci/Dockerfile:24-27,99-104; .github/workflows/vphone-wda.yml:31-32; docs/02-from-scratch.md:183-187_
- **QEMU invocation**: HOME=$QEMU_HOME XDG_CACHE_HOME=$QEMU_HOME/.cache GFX=1 WINDOW=0 SMP=$SMP MEM=$MEM LP_NUM_THREADS=$((SMP>2?SMP-2:1)) VK_DRIVER_FILES=${VK_DRIVER_FILES:-/usr/share/vulkan/icd.d/lvp_icd.json} "$VPHONE/run-vphone.sh" "$WORK/vm" -nic "user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:${WDA_PORT}-:8100" [-qmp unix:$WORK/qmp.sock,server=on,wait=off when snapshotting] ${VPHONE_QEMU_ARGS} > $WORK/serial.log 2>&1 < /dev/null &  
  _source: ci/vphone-ci-run.sh:143-149_
- **QEMU defaults**: Env defaults: VPHONE=$HOME/vphone-linux, VPHONE_REF_VM=/data/vm, VPHONE_WORK=/tmp/vphone-job, CID=3, SMP=8, MEM=8G, WDA_PORT=8100, WDA_CONFIG=<dirname REF>/wda.xctestconfiguration. Machine is the 'vresearch101' QEMU machine (TCG). SMP=12 on a 16-vCPU host was slower than 8.  
  _source: ci/vphone-ci-run.sh:18-25; ci/Dockerfile:65; README.md:44; docs/07-limits-and-next-steps.md:9-10_
- **QEMU alt netdev form**: Alternative to -nic: -netdev "user,id=n0,hostfwd=tcp:127.0.0.1:8100-:8100" -device "virtio-net-pci,netdev=n0,romfile=". romfile= avoids 'failed to find romfile efi-virtio.rom' when the QEMU binary is copied without its tree.  
  _source: perf/gcp/criu-try.sh:39-40; docs/05-pitfalls.md:30_
- **/dev/shm preflight**: Before booting: fallocate -l "$MEM" /dev/shm/vphone-probe-$$ then unlink. If it fails: error '/dev/shm cannot hold $MEM' and exit 2. The guest RAM is a file in /dev/shm. A small shm or the systemd>=258 per-user quota makes QEMU die later with SIGBUS (rc=135) and no message.  
  _source: ci/vphone-ci-run.sh:84-91; docs/05-pitfalls.md:15-16; docs/02-from-scratch.md:54-60_
- **per-job disk overlay**: Copy the small files of the reference VM (excluding Disk.img, Disk.qcow2, .qemu.pid), symlink Disk.img, then qemu-img create -q -f qcow2 -F raw -b $REF/Disk.img $WORK/vm/Disk.qcow2. If the reference has a Disk.qcow2, back the overlay with that instead (-F qcow2 -b $REF/Disk.qcow2); otherwise the SEP panics (sks). run-vphone.sh boots Disk.qcow2 when present. Never boot two VMs on the same Disk.img (file.locking=off corrupts APFS). The overlay takes 3 s versus 72-81 s for a full copy.  
  _source: ci/vphone-ci-run.sh:93-121; docs/02-from-scratch.md:169-171; docs/04-measurements.md:49_
- **GPU shader cache seeding**: VPHONE_GPU_CACHE (default <dirname REF>/gpu-cache) is copied into $WORK/home/.cache. reims-vgpu keeps translated shaders under $HOME/.cache and Mesa under $XDG_CACHE_HOME.  
  _source: ci/vphone-ci-run.sh:124-136_
- **lavapipe pin**: Use Mesa 26.0.8 lavapipe (LLVM 21) through its own ICD /opt/lvp-26.0.8/lvp_icd.json and VK_DRIVER_FILES. Mesa 26.2.4 (LLVM 22) segfaults QEMU right after the unlock. Set VK_DRIVER_FILES in every entry point.  
  _source: ci/Dockerfile:72-83; docs/05-pitfalls.md:26,28_
- **vphoned transport**: vphoned is an HTTP/1.1 server on guest vsock port 1339, default CID 3. Python client: socket(AF_VSOCK, SOCK_STREAM).connect((cid, 1339)). Node (no AF_VSOCK) spawns socat per request: socat -T <secs> 'STDIN,ignoreeof!!STDOUT' 'VSOCK-CONNECT:<cid>:1339,setsockopt=40:2:x0000400000000000,setsockopt=40:0:x0000400000000000'. A TCP bridge option is: socat TCP-LISTEN:13390,bind=127.0.0.1,reuseaddr,fork VSOCK-CONNECT:3:1339,... (default TCP port 13390).  
  _source: ci/vphoned.js:3-12,36-45,69-73; perf/rpc.py:18-20_
- **vsock buffer sizes**: setsockopt level 40 (AF_VSOCK), opt 2 (SO_VM_SOCKETS_BUFFER_MAX_SIZE) and opt 0 (SO_VM_SOCKETS_BUFFER_SIZE) are set to 0x0000400000000000 as socat hex bytes, i.e. 4 MiB as a little-endian u64. Reason: Linux caps the send credit at the buffer size and iOS only sends a credit update when its 512 KiB window is nearly full, so uploads stall with 256 KiB. Mapping opt numbers 0 and 2 to these names is from Linux headers, not the repo.  
  _source: ci/vphoned.js:17-19,69_
- **vphoned request bytes**: Exact request: '<METHOD> <path> HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n' + (when there is a body: 'Content-Type: <ct>\r\nContent-Length: <n>\r\n') + '\r\n' + body. Do NOT half-close (shutdown write): vphoned drops a half-closed connection before it answers.  
  _source: ci/vphoned.js:11-12,97-99,143; perf/rpc.py:22-26_
- **vphoned response parsing**: Read until \r\n\r\n, parse 'HTTP/1.[01] NNN' and headers. If Transfer-Encoding is chunked, decode the chunks; else if Content-Length is present, stop after that many bytes; else read to EOF. vphoned keeps the connection open about 30 s after replying, so you must stop at Content-Length (with socat it took 30-45 s per call; the Node client takes under 1 s).  
  _source: ci/vphoned.js:106-130,177-191; docs/05-pitfalls.md:37; docs/04-measurements.md:77-78_
- **vphoned RPC envelope**: POST /v1/rpc with Content-Type application/json and body {"method":"<name>","params":{...},"id":<int>}. Reply JSON has either "result" or "error" (error object with "code" and "message"). The client returns json.result, or the whole json if result is undefined.  
  _source: ci/vphoned.js:151-165; ci/rpc.js:17_
- **vphoned health**: GET /v1/health with no body. Ready check: the reply contains '"status"'. It can return health_check_timed_out while RPCs work: do not treat that as down; use a real RPC as the liveness check.  
  _source: ci/wda-up.sh:28-39; perf/rpc.py:47; docs/05-pitfalls.md:40_
- **vphoned file upload**: PUT /v1/files/content?path=<encodeURIComponent(absolute guest path)> with Content-Type application/octet-stream and raw bytes. Success is HTTP 200. Timeout is max(timeout, 600000 ms).  
  _source: ci/vphoned.js:167-174_
- **install-ipa flow**: Upload the ipa to /var/root/Library/Caches/<basename>.ipa, then rpc apps.install {"path":guest} (result has .msg). Optional rpc apps.info {"bundle_id":id} returns result.bundle_path, result.data_path and result.entitlements. vphoned signs the app inside the guest, so an unsigned build is fine. Client timeout is 600000 ms. Install took 11.7 s for the test app.  
  _source: ci/install-ipa.js:2-23; wda/install-wda.js:13-20; docs/04-measurements.md:35_
- **vphoned methods used (params)**: screen.unlock {timeout_ms:60000}; services.load {paths:[plist], override:true}; services.status {label}; services.kickstart {label:'com.apple.SpringBoard', kill:true, force:true}; settings.set {domain, key, value, type:'float'|'bool'}; location.services {enabled:true}; location.set {latitude, longitude}; apps.install {path}; apps.info {bundle_id}; apps.terminate {bundle_id}; processes.list {} -> result.processes[{pid,name}]; files.read {path, limit, offset, binary:true} -> result.size and result.content (base64 when binary); files.write {path, content}; files.mkdir {path}; files.symlink {target, link, replace:true}; files.chmod {path, mode:'755'}; script.eval {source, timeout_ms}; logs.crashes {bundle_id}; logs.crash {path}; system.shutdown {force:true}; services.profile {}; services.profile.apply {profile:'trimmed', force:true}  
  _source: ci/wda-up.sh:44,48,54-55,63-64,68,111,133-135,156,166,190; ddi/ddi-install.js:36-43,68-72; ci/rpc.js:7-9; perf/trim.sh:7-11_
- **apps.launch existence**: An apps.launch method is mentioned only as a timing (231 s on a 4-thread laptop). Its params are not shown in this repo.  
  _source: docs/04-measurements.md:79_
- **script.eval**: Runs JavaScriptCore with an Objective-C bridge (ObjC.use("Class"), selectors with '_', sleep(n), print()) in a fresh process per call. The printed output comes back in the reply (wda-up greps for 'launch requested' and 'pid N'). Loading XCTestCore inside it gets the process killed with signal 9.  
  _source: docs/03-webdriveragent.md:16-19; ci/wda-up.sh:83-104,202-208; docs/05-pitfalls.md:42_
- **WDA launch**: script.eval source: load /System/Library/PrivateFrameworks/FrontBoardServices.framework. Env: XCTestManagerVariant=DDI, XCTestConfigurationFilePath=<data_path>/tmp/wda.xctestconfiguration, USE_PORT=8100, NSUnbufferedIO=1. __DebugOptions: {__Environment: env, __StdOutPath: <data>/tmp/wda-stdout.txt, __StdErrPath: <data>/tmp/wda-stderr.txt}. opts: {__DebugOptions, __UnlockDevice: true}. Then s=FBSSystemService.sharedService(); s.openApplication_options_withResult_(bundle, opts, null); sleep(6); print('launch requested, pid '+s.pidForApplication_(bundle)). timeout_ms = WDA_LAUNCH_SCRIPT_MS (default 40000). Bundle is com.facebook.WebDriverAgentRunner.xctrunner.  
  _source: ci/wda-up.sh:9,75-105_
- **WDA config upload**: data_path = apps.info(com.facebook.WebDriverAgentRunner.xctrunner).result.data_path. Upload wda.xctestconfiguration (an NSKeyedArchiver XCTestConfiguration built on macOS) to <data_path>/tmp/wda.xctestconfiguration. The configuration embeds the app's install path, so rebuild it after reinstalling WDA.  
  _source: ci/wda-up.sh:67-73; docs/03-webdriveragent.md:53-60_
- **WDA host reachability**: QEMU user-mode (slirp) networking with hostfwd=tcp:127.0.0.1:${WDA_PORT}-:8100. Guest WDA listens on 8100 (USE_PORT). The host polls http://127.0.0.1:$WDA_PORT/status; tests get WDA_URL=http://127.0.0.1:${WDA_PORT}. Parallel VMs used CID 100+i and port 8300+i.  
  _source: ci/vphone-ci-run.sh:147,171; ci/wda-up.sh:212; docs/03-webdriveragent.md:80-83; perf/c48/par48.sh:2_
- **wda-up ordering**: 1) Poll health every 2 s until it contains '"status"' (VPHONED_UP_TIMEOUT default 900 s; stop early if QEMU_PID is dead). 2) screen.unlock {timeout_ms:60000}, up to 3 tries. 3) services.load of the testmanagerd plist. 4) Optional WDA_WATCHDOG_SCALE: settings.set FBLaunchWatchdogScale, kickstart SpringBoard, sleep 15, unlock again. 5) location.services and location.set (48.8584, 2.2945). 6) apps.info, then upload the config. 7) Launch loop.  
  _source: ci/wda-up.sh:35-73_
- **WDA readiness loop**: Up to 4 attempts. Per attempt: send the launch RPC (client timeout WDA_LAUNCH_SCRIPT_MS/1000+30 s). If the output lacks 'launch requested', sleep 3 and retry. Then poll every 1 s with curl -sf -m 4 /status. Every 3rd poll, check processes.list by pid or by name containing 'WebDriverAgent' (the kernel cuts names to 16 chars: 'WebDriverAgentRu'). WDA_ATTEMPT_S=75 bounds an attempt while the process has not been seen. Once seen, if it is up WDA_STUCK_S=90 s without /status it is marked stuck: tail stderr and stdout via files.read (last 3000 bytes), FrontBoard terminateApplication_forReason_andReport_withDescription_(bundle,5,false,...) polling pidForApplication_ up to 10 s, then apps.terminate. If FrontBoard still holds a pid, kickstart SpringBoard, sleep 15, unlock. Then sleep 5 and relaunch. If the process went away (seen, then down), report the newest crash via logs.crashes/logs.crash and relaunch. Success prints value.message, value.build.version and value.os.version from /status.  
  _source: ci/wda-up.sh:107-244_
- **first launch dies**: The first accepted WDA launch after a boot often ends quietly; the next one serves :8100 about 10 s later. FrontBoard reports pid -1 at launch.  
  _source: docs/03-webdriveragent.md:77-78; docs/05-pitfalls.md:53_
- **logs**: Host-side logs: the QEMU stdout and stderr (serial console) go to $WORK/serial.log. Guest-side logs: WDA stdout and stderr files in its data container, read with files.read in offset/limit chunks; crash reports via logs.crashes {bundle_id} (the code regex-scans the result for paths ending .ips or .crash) and logs.crash {path}. logs.syslog exists but its 'seconds' must be 0.1-60, so you need several calls of 60 s or less. Its other params and reply shape are not shown. Large replies (over 8-16 KB) get lost on a busy guest, so use offset/limit.  
  _source: ci/vphone-ci-run.sh:148; ci/wda-up.sh:131-138,155-180; docs/05-pitfalls.md:38-39_
- **timings**: QEMU start to vphoned answering: about 90-120 s (CPX62). Unlock, testmanagerd, location and config: 15 s with the Node client (6 min with socat). WDA launch to ready: about 100 s. WDA ready after job start: 361 s on CPX62, 315 s on CCX43, 110-152 s on GCP c4d-16. Boot to unlocked home screen: 220 s. WDA session creation: about 87 s with Safari cold, 3-8 s warm. A tap takes 3-5 s, typing a word 10-13 s. A CRIU snapshot restore takes 7-20 s (2.7 s in the prototype).  
  _source: docs/04-measurements.md:14,29,43,47-53,89-95; docs/02-from-scratch.md:211-213; docs/07-limits-and-next-steps.md:24-25_
- **timings.json**: $WORK/timings.json keys: snapshot, copy_vm_s, seed_caches_s, qemu_started_s, resumed_s, wda_ready_s, warmed_up_s, tests_done_s, test_exit.  
  _source: ci/vphone-ci-run.sh:42-52_
- **QMP**: QMP over the unix socket $WORK/qmp.sock: read the greeting line, send {"execute":"qmp_capabilities"}\n, read a line, send the command, then read lines until one contains "return" or "error". Commands used: stop, cont, query-status, screendump {filename: .ppm}.  
  _source: ci/vphone-ci-run.sh:31-41; perf/gcp/criu-try.sh:15-26,72-73_
- **DDI role**: The Xcode 26.6 iOS_DDI cryptex provides testmanagerd plus the XCTest and XCUIAutomation frameworks needed by XCUITest/WDA. It cannot be mounted at /System/Developer (sealed volume). patch-ddi.py rewrites the bytes /System/Developer to /var/jb/Developer (same 17 bytes) in the Mach-Os (magics cafebabe, cffaedfe, feedfacf, bebafeca) and re-signs ad hoc with rcodesign sign --binary-identifier <orig ident>. 27 binaries get patched. ddi-install.js uploads everything to /var/jb/Developer and writes the launchd plist com.apple.dt.testmanagerd (Program /var/jb/Developer/usr/libexec/testmanagerd; MachServices com.apple.dt.testmanagerd.control, .runner, .uiprocess; UserName mobile; POSIXSpawnType Interactive). That plist must be loaded with services.load at every boot. The WDA build must come from the same Xcode as the DDI.  
  _source: docs/03-webdriveragent.md:21-37,50; ddi/patch-ddi.py:1-32; ddi/ddi-install.js:47-72; ci/wda-up.sh:48_
- **WDA app fixes**: Plug-in id becomes com.facebook.WebDriverAgentRunner.xctrunner.tests; add the DDI frameworks the app lacks; sign the executable with get-task-allow; zip timestamps must be >= 1980.  
  _source: docs/03-webdriveragent.md:45-51_
- **WDA HTTP routes used**: GET /status; POST /session {capabilities:{alwaysMatch:{bundleId, shouldWaitForQuiescence:false}}}; POST {S}/element and {S}/elements {using, value}; POST {S}/element/{id}/click; POST {S}/element/{id}/value {value:[chars], text, frequency}; GET {S}/element/{id}/attribute/{name}, /rect, /text; GET {S}/screenshot (base64 PNG in value); POST {S}/wda/dragfromtoforduration; POST {S}/wda/keys {value:[...]}; POST {S}/wda/apps/launch and /wda/apps/terminate {bundleId}; GET {S}/window/size; alert routes. Send Content-Length, never chunked ('Transfer-Encoding is not supported'). Use no 300 s header timeout. Typing frequency should be 15 keys/s (60 drops keys).  
  _source: tests/testapp.mjs:52-104; tests/the-internet-wda.mjs:76-84,180,333-343; tests/my-demo-app.mjs:73-80; tests/http.mjs:3-35; docs/03-webdriveragent.md:94-97_
- **vsock CID collision**: Two VMs with the same CID make QEMU exit with 'vhost-vsock: unable to set guest cid: Address already in use'. Fix: a unique CID per VM, or a netns per VM with sysctl net.vsock.child_ns_mode=local (Linux >= 7.0). Host setup: modprobe vhost_vsock && chmod 666 /dev/vhost-vsock at every boot.  
  _source: docs/05-pitfalls.md:31,116; ci/vphone-snapshot.sh:112-114; ci/provision/cloud-init.yaml:26_
- **other pitfalls**: vphoned is deaf on about 1 boot in 15-20: detect it and reboot. Parallel requests queue inside vphoned and time out, so serialize (one at a time). The screen.unlock default timeout of 10 s is too short; use 60000. Apps get killed by the scene-create watchdog: set FBLaunchWatchdogScale=40 and kickstart SpringBoard. Apps needing Apple-provisioned entitlements lose them when vphoned re-signs. The guest looks jailbroken. App Store builds are FairPlay-encrypted.  
  _source: docs/05-pitfalls.md:21,23,41,99-101; ci/vphoned.js:49-51_
- **CRIU snapshots**: Needs a QEMU with VPHONE_VSOCK_DETACH=1 (patches 0004 and 0006): QMP stop closes /dev/vhost-vsock and cont reopens it with the same CID. CRIU config: 'ghost-limit 16G', 'link-remap', 'tcp-close'. podman container checkpoint --create-image IMG --tcp-established --file-locks; podman container restore --name N --file-locks IMG. vphone-ci-run.sh resume exits 3 when there is nothing to resume.  
  _source: ci/vphone-snapshot.sh:110-122,85,153; ci/vphone-ci-run.sh:12-16,54-81,138-142; docs/05-pitfalls.md:117-127_

## Unknowns

- Full vphoned method catalog and response JSON shapes beyond the fields used here (result.msg, bundle_path, data_path, entitlements, processes[].pid/name, files.read size/content). The authoritative source is vphone-linux / vphone-cli (tools/vphoned.sh), which is not in this repo.
- logs.syslog parameters other than 'seconds' (0.1-60) and its reply format: only mentioned in docs/05-pitfalls.md:39, never called in code.
- apps.launch parameters: only a timing is mentioned (docs/04-measurements.md:79).
- Whether vphoned offers screenshot, tap or HID input RPCs: this repo uses WDA for all UI interaction. A 'screenshot' timing at docs/04-measurements.md:79 does not name the method.
- Exact flags that run-vphone.sh passes to QEMU (machine, vsock device, guest-cid, memory-backend in /dev/shm). It lives in vphone-linux at commit 5c4e0ec and is not in this repo.
- Format of the vphoned error object beyond {code, message}; whether HTTP status codes other than 200 are used for RPC errors.
- How vphoned's apps.install signing preserves entitlements: stated in docs only (docs/03-webdriveragent.md:16-17).
- The contents of wda/prepare-wda.py and wda/make-xctestconfig.swift were not read in detail (the XCTestConfiguration fields are summarized from docs/03:55-58).

## Recommendation

Talk to vphoned natively in Rust over AF_VSOCK, without a socat bridge. Use a raw libc socket or the `vsock` crate. Before connect, setsockopt(fd, 40 /*AF_VSOCK*/, 2, u64 4 MiB) and setsockopt(fd, 40, 0, u64 4 MiB), as in ci/vphoned.js:17-19,69.

Write the HTTP/1.1 request by hand: Host: localhost, Connection: close, Content-Type and Content-Length only when there is a body. Never shutdown(Write): vphoned drops half-closed connections. Parse the headers, then stop at Content-Length or decode chunked. Do not wait for EOF; vphoned lingers about 30 s.

Serialize all calls behind a tokio Mutex (one in flight per VM). Increment the id per call.

Suggested API:
- `struct Vphoned { cid: u32, port: u32 /*1339*/, lock: Mutex<()>, next_id: AtomicU64 }`
- `async fn request(&self, method: &str, path: &str, body: Option<(&[u8], &str)>, timeout: Duration) -> Result<HttpReply>`
- `async fn rpc(&self, method: &str, params: serde_json::Value, timeout: Duration) -> Result<serde_json::Value>` posts {method, params, id} to /v1/rpc and maps the "error" object {code, message} to a typed error.
- `async fn health(&self) -> Result<bool>` treats any body containing "status" as up. Do not treat health_check_timed_out as dead.
- `async fn upload(&self, guest_path: &str, data: &[u8]) -> Result<()>` sends PUT /v1/files/content?path=<urlencoded>, expects 200, timeout 600 s or more.
- `async fn read_file_chunked(&self, path, offset, limit) -> Result<Vec<u8>>` uses files.read {binary:true} with base64 content, chunks of 3000 bytes or less to stay under the 8-16 KB reply-loss limit.
- `install_ipa(local) -> AppInfo` uploads to /var/root/Library/Caches/<name>, calls apps.install {path}, then apps.info {bundle_id} to get bundle_path and data_path.

For logs:
- `syslog(seconds <= 60)` loops logs.syslog.
- `crashes(bundle_id)` calls logs.crashes; `crash(path)` calls logs.crash.
- `serial_log()` tails $WORK/serial.log.

VM launcher:
1. Preflight: fallocate MEM in /dev/shm; check /dev/vhost-vsock is accessible.
2. Create the qcow2 overlay (back it with Disk.qcow2 when the reference has one).
3. Seed the GPU cache.
4. Spawn run-vphone.sh with env GFX=1 WINDOW=0 SMP=8 MEM=8G LP_NUM_THREADS=SMP-2 VK_DRIVER_FILES=<Mesa 26.0.8 lvp ICD> HOME/XDG_CACHE_HOME=<job dir>, plus the extra arg -nic user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:<port>-:8100 and optionally -qmp unix:<job>/qmp.sock,server=on,wait=off.
5. Allocate a unique CID and port per VM.

Readiness state machine (port of wda-up.sh):
1. Poll health every 2 s up to 900 s, aborting if QEMU dies.
2. screen.unlock {timeout_ms:60000}, 3 tries.
3. services.load of /var/jb/Developer/LaunchDaemons/com.apple.dt.testmanagerd.plist with override:true.
4. Optionally FBLaunchWatchdogScale plus kickstart SpringBoard.
5. location.services and location.set.
6. apps.info for data_path, then upload the xctestconfiguration to <data>/tmp/.
7. Launch with the exact script.eval FrontBoard script.
8. Poll /status every 1 s, check processes.list every 3rd tick, apply the 75 s/90 s bounds, run the terminate and relaunch path, up to 4 attempts.

Implement screenshot, tap, swipe, type and UI tree as a WDA HTTP client on 127.0.0.1:<port>:
- GET /session/{id}/screenshot (base64 PNG).
- POST /session/{id}/element/{eid}/click, or POST /wda/tap for coordinates.
- POST /wda/dragfromtoforduration for swipes.
- POST /element/{eid}/value with frequency 15, or /wda/keys.
- For the UI tree, GET /source (not used in this repo; standard in WDA).

The HTTP client must send Content-Length and have no 300 s header timeout. Expose a QMP helper (stop, cont, screendump) as a fallback screenshot path that does not need WDA.
