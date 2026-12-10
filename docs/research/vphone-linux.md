# vphone-linux

vphone-linux (MIT glue) boots a vphone-cli iOS VM bundle (Disk.img, nvram.bin, OpenAVB/OpenSEP or AVPBooter ROMs, SEPStorage, config.plist) on Linux using a forked QEMU with a custom `-M vresearch101` machine. On x86_64 it runs under TCG. On Apple Silicon Linux it can use KVM, but only with a patched kernel (linux-aurora-kvm). A paravirtual GPU (reims-vgpu plus metal2vulkan, statically linked into QEMU) renders through host Vulkan. The tools for macbox fall into two control planes. (1) QMP: `screendump`, plus `input-send-event` for absolute pointer and buttons, which drives the guest's usb-touchscreen, and `send-key`. (2) vphoned, vphone-cli's guest daemon: HTTP/1.1 over vsock port 1339, with `GET /v1/health`, `POST /v1/rpc` (JSON-RPC-like) and `GET/PUT /v1/files/content`. Its RPC methods cover install/launch/terminate/uninstall, screenshot (base64 JPEG), tap/swipe/button, syslog, crash logs, files, processes, services, settings and shutdown. The submodules (qemu, reims-vgpu, metal2vulkan) are empty in this checkout, and vphoned's server source is not in the repo, so device internals and the full vphoned API cannot be checked here.

## Facts

- **QEMU launch: machine**: exec "$QEMU" -M "vresearch101,ecid=$ecid,sep-rom=$VM/$seprom_name[,serial=$SERIAL][,gfx-device=apple-gfx-mmio,memory-backend=ram0,gfx-modes=${GFX_MODES:-$GFX_RES@60}]" ...; ecid read from $VM/ecid (hex, whitespace stripped); serial from $VM/serial if present. Optional taskset -c $VPHONE_CPUS (defaults to /sys/devices/cpu_core/cpus on hybrid Intel).  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:30-40,95,235-241_
- **QEMU launch: ROM names**: ROM filenames are read from config.plist romImages.avpBooter / romImages.avpSEPBooter (python plistlib). The fallbacks are AVPBooter.vresearch1.bin and AVPSEPBooter.vresearch1.bin. new-vm.sh bundles use OpenAVB.bin / OpenSEP.bin.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:34-37; docs/CREATE-ON-LINUX.md:51_
- **QEMU launch: accel**: ACCEL=kvm -> `-accel kvm,kernel-irqchip=off`; otherwise `-accel tcg,tb-size=${TB_SIZE:-2048}`  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:46-50_
- **QEMU launch: cpu/mem/bios/drives**: `-smp $SMP,maxcpus=$((SMP+1)) -m $MEM -bios $VM/$rom_name -drive file=$VM/nvram.bin,if=pflash,format=raw,offset=16384,file.locking=off`, then a pflash drive for Disk.img, then `-drive file=$VM/Disk.img,if=none,id=root-pci,format=raw,file.locking=off`, then `-drive file=$VM/nvram.bin,if=none,id=aux-pci,format=raw,offset=16384,file.locking=off -serial mon:stdio`. If SEPStorage exists: `-drive file=$VM/SEPStorage,if=none,id=sep-storage,format=raw,file.locking=off`. Defaults: SMP=8, MEM=8G. maxcpus=SMP+1 because the SEP is an extra CPU.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:27-28,61-83; docs/ARCHITECTURE.md:65-66_
- **QEMU launch: qcow2 overlay**: If $VM/Disk.qcow2 exists (created with `qemu-img create -f qcow2 -F raw -b ...`), the pflash is `file=$VM/Disk.img,if=pflash,format=raw,readonly=on,file.locking=off` and the root disk is `file=$VM/Disk.qcow2,if=none,id=root-pci,format=qcow2`.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:51-60_
- **QEMU launch: GPU**: With GFX=1, GFX_RES defaults to $VM/gfx-res or 1290x2796. Adds `-object memory-backend-file,id=ram0,size=$MEM,mem-path=/dev/shm,share=on,align=2M` (on 16 KiB-page hosts: `memory-backend-memfd,id=ram0,size=$MEM,share=on,seal=on`), `-global apple-gfx-mmio.resolution=$GFX_RES` and `-global apple-gfx-mmio.process-isolation=${GFX_ISOLATION:-on}`. Optional `-global apple-gfx-mmio.pixels-per-inch=$GFX_PPI`. The script checks that /dev/shm has room for MEM. Env: REIMS_VGPU_WINDOW=${WINDOW:-0}, REIMS_VGPU_WINDOW_TITLE, VK_DRIVER_FILES (NVIDIA ICD, or lavapipe on WSL), REIMS_VGPU_CENSUS_DIR=$PWD/runs/census.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:85-163_
- **QEMU launch: display**: Always `-display none`. The only visible output is reims-vgpu's own SDL3 window when REIMS_VGPU_WINDOW=1 (WINDOW=1). There is no VNC/SPICE option in the launcher.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:186; docs/ARCHITECTURE.md:136_
- **QEMU launch: TCG/USB env switches**: Exported env vars: VPHONE_TARGET_PAGE_BITS=14, VPHONE_TLB_RANGE_PAGES=1, VPHONE_XPAGE_LINKS=1, VPHONE_RET_PREFETCH=2, QEMU_TLB_UNSYNCED=2, VPHONE_XHCI_NONREMOVABLE=0x1fe. The last one is required for iOS to accept the touchscreen as the built-in digitizer.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:164-185_
- **QEMU launch: vsock**: CID=${CID:-3} (0 = no vsock), VSOCK=${VSOCK:-vhost}, VSOCK_DIR=${VSOCK_DIR:-/tmp/vphone-vsock}. vhost: `-device vhost-vsock-pci,guest-cid=$CID` (needs /dev/vhost-vsock on the host). uds: `-device virtio-vsock-uds-pci,guest-cid=$CID,uds-path=$VSOCK_DIR/$CID.sock` (only in the unmerged QEMU branch vsock-uds). VSOCK=auto probes `$QEMU -device help` for "virtio-vsock-uds-pci".  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:188-216; docs/ARCHITECTURE.md:117-121_
- **QEMU launch: debug/QMP**: LOG -> `-D file`, DFLAGS -> `-d flags`, TRACE -> `-trace`, GDB=<port> -> `-gdb tcp:127.0.0.1:$GDB -S`. QMP is not on by default: pass extra args such as `-qmp unix:$R/qmp.sock,server,nowait` (boot-test.sh does this). QMP serves one client at a time. setup/create-vm.sh adds QMP only if VPHONE_FIRST_BOOT_QMP is set.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:227-230; tools/boot-test.sh:36-39; docs/TOOLS.md:8-9; docs/SETUP.md:19-22_
- **Machine devices**: The vresearch101 machine has these built in: GICv3 + GICv2m, PL011, RTC, cfg/bdif/AES, and PCIe with Apple virtio-blk (root), xHCI (usb-kbd on root port 1; usb-hub on root port 2 with usb-touchscreen 05ac:8108 on port 2.1), vhost-vsock and virtio-net. apple-gfx-mmio: GPU at 0x30200000 (SPI 0x11), IOSurface mapper at 0x30210000 (SPI 0x10). Machine options: ecid, serial, sep-rom, gfx-device, gfx-modes ('/'-separated, e.g. 1290x2796@60), memory-backend.  
  _source: YahiaAngelo_vphone-linux/docs/ARCHITECTURE.md:13-16,36-38,86-90,130-133_
- **Launcher wrapper**: setup/start-vm.sh runs `GFX=1 WINDOW=$WINDOW_OPT CID=$CID setsid run-vphone.sh $VM > $VM/serial.log 2>&1 < /dev/null &`. It then polls `vphoned.sh GET /v1/health` for '"status":"ok"' (up to 90 tries, 10 s apart) and calls screen.unlock until the reply contains '"locked":false'. Options: --no-window (headless), --cid N, --stop (RPC system.shutdown {force:true}). VM library: ~/vphone-setup-work/devices/NAME; the CID is stored in $VM/cid.  
  _source: YahiaAngelo_vphone-linux/setup/start-vm.sh:56-57,93,140-160; setup/lib/common.sh:14_
- **vphoned transport**: vphoned listens on guest vsock port 1339 and speaks HTTP/1.1. Requests must carry `Host: localhost` or vphoned refuses them. The client must keep its write side open: vphoned drops a half-closed connection before answering. Host send buffer: set SO_VM_SOCKETS_BUFFER_MAX_SIZE and then SO_VM_SOCKETS_BUFFER_SIZE to 4 MiB (4<<20). Otherwise host-to-guest bodies over 256 KiB stall, because iOS sends a credit update only near its 512 KiB window. socat form: VSOCK-CONNECT:$cid:1339,setsockopt=40:2:x0000400000000000,setsockopt=40:0:x0000400000000000  
  _source: YahiaAngelo_vphone-linux/tools/vphoned.sh:9-34; tools/app-logs.py:50; tools/install-ipa.py:21-29_
- **vphoned UDS (hybrid vsock) handshake**: With VSOCK=uds: connect AF_UNIX to $VSOCK_DIR/$CID.sock and send `CONNECT 1339\n`. The reply is a line `OK <n>\n` (Firecracker style), and then the HTTP exchange runs as normal. guest-get.py reads that line byte by byte up to '\n'.  
  _source: YahiaAngelo_vphone-linux/tools/guest-get.py:7-13; run-vphone.sh:189-190; docs/ARCHITECTURE.md:119_
- **vphoned RPC envelope**: Request: `POST /v1/rpc HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: N\r\n\r\n{"method":M,"params":{...},"id":1}`. Response: HTTP with Content-Length. The body is {"type":"response","id":1,"result":{...}} or {"type":"response","id":1,"error":{"code":str,"message":str}}. Errors come with HTTP 400, e.g. code "invalid_operation" with message "Unknown method: X", or code "unavailable".  
  _source: YahiaAngelo_vphone-linux/tools/guest-dt-scale.py:127-161_
- **vphoned health**: `GET /v1/health` returns a JSON body containing name=="vphoned", status=="ok" and capabilities (a list, e.g. containing "clock"). `GET /v1/device` also exists (example only, shape unknown).  
  _source: YahiaAngelo_vphone-linux/tools/window/vphone-window.py:129-131,196-200; tools/vphoned.sh:5-6_
- **vphoned file upload**: `PUT /v1/files/content?path=<guest path>[&mode=755] HTTP/1.1` with Host: localhost, Content-Type: application/octet-stream, Content-Length and a raw body. A 200 status means success. install-ipa uploads to /var/root/Library/Caches/<basename>.ipa.  
  _source: YahiaAngelo_vphone-linux/tools/install-ipa.py:71-79; tools/vphoned-update.sh:48-51_
- **vphoned file download**: `GET /v1/files/content?path=<urlquoted>` streams with Content-Length, but on vhost-vsock it stops after 64 KiB. The workaround is RPC files.read {path, binary:true, limit:N}, which returns result {content: base64, size, truncated}.  
  _source: YahiaAngelo_vphone-linux/tools/guest-get.py:19; tools/guest-read.py:1-24; README.md:122-123_
- **vphoned RPC: apps**: apps.install {path:<guest ipa path>}: vphoned signs the app in the guest, so no Apple ID is needed. apps.launch {bundle_id}. apps.terminate {bundle_id}. apps.uninstall {bundle_id, force:true}: without force it asks.  
  _source: YahiaAngelo_vphone-linux/tools/install-ipa.py:83,87; docs/APP-DEVELOPMENT.md:139-150_
- **vphoned RPC: screen/input**: screen.screenshot {} returns result.data = base64 JPEG. input.tap {x,y} in screen POINTS (430x932 on iPhone 16 Pro). input.swipe {x1,y1,x2,y2,seconds,steps}. input.button {name: home|power|wake|volume-up|volume-down}. device.screen returns {width,height,scale?} in points. display.metrics returns {available,source,reason,display_id,bounds,reference_bounds,point_scale}. screen.unlock {} returns a result containing locked:false. notify.state {name} returns {state:0|1}, e.g. com.apple.springboard.lockstate. display.orientation returns fold_angle. display.posture {position: open|book|closed}.  
  _source: YahiaAngelo_vphone-linux/docs/APP-DEVELOPMENT.md:136-141; tools/window/vphone-window.py:245-345; tools/guest-dt-scale.py:169-215_
- **vphoned RPC: logs**: logs.syslog {seconds, process, max_lines} blocks for `seconds` and returns {entries:[{date,level,subsystem,category,message,...}], truncated}. app-logs.py sets its socket timeout to seconds+60. logs.crashes {bundle_id} lists crash reports. logs.crash {path} reads one.  
  _source: YahiaAngelo_vphone-linux/tools/app-logs.py:68-80; docs/APP-DEVELOPMENT.md:126-127_
- **vphoned RPC: misc**: files.list {path} returns {entries:[{name}]}. files.write {path, content, encoding:"base64"?}. files.remove. files.chmod {path, mode:"755"}. processes.list returns {processes:[...]}. processes.kill {pid, signal, force}. services.load {paths:[plist]}, services.unload, services.disable {label, force}, services.kickstart {label, kill, force}, services.profile.apply {profile, allow, force}. settings.set {domain,key,value,type}. script.eval {source}. time.clock {time:<epoch float>} returns {automatic, changed}. setup.status returns data_migration_done. setup.skip {force:true}. system.shutdown {force:true}. agent.apply_update {sha256}.  
  _source: YahiaAngelo_vphone-linux/tools/guestbench/run.py:75-127; tools/guest-top.py:60; docs/TROUBLESHOOTING.md:63-64; tools/service-profile.py:75; tools/auto-lock-never.py:68; tools/window/vphone-window.py:220; setup/create-vm.sh:598-626; setup/start-vm.sh:93; tools/vphoned-update.sh:67; docs/PERFORMANCE.md:310_
- **QMP screen + input**: Screenshot: {"execute":"screendump","arguments":{"filename":P,"format":"png"|"ppm"}}. Tap: input-send-event events [{type:abs,data:{axis:x,value:int(x/1290*32767)}},{type:abs,data:{axis:y,value:int(y/2796*32767)}}], then sleep 50 ms, then {type:btn,data:{down:true,button:left}}, then sleep 120 ms, then down:false. Swipe: press, 20 abs moves over 300 ms, release. Home: middle-button press/release, which QEMU turns into Cmd+H. Keys: send-key {keys:[{type:qcode,data:K}]}. Coordinates are on the 1290x2796 grid whatever GFX_RES is. Handshake: read the greeting line, then qmp_capabilities.  
  _source: YahiaAngelo_vphone-linux/tools/qmp.py:16-87; docs/TOOLS.md:13-14,49_
- **Touch/Home semantics**: usb-touchscreen has 4 fingers, but QEMU's absolute pointer drives finger 0 only. A drag that starts in the bottom 1% and rises at least 12% of the screen, or a middle click, sends Cmd+H on the USB keyboard (VPHONE_TOUCH_HOME=0 disables this).  
  _source: YahiaAngelo_vphone-linux/docs/ARCHITECTURE.md:88-98_
- **Window control socket**: reims-vgpu window control socket at REIMS_VGPU_WINDOW_CONTROL (default $XDG_RUNTIME_DIR/vphone-window-$CID.sock). Line protocol: `toolbar ATLAS PX id,id,...`, `toolbar off`, `rotate 0|90|180|270`; the window replies `button ID`.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:221-225; docs/TOOLS.md:76-78_
- **Snapshots**: There is no savevm/loadvm/migration support or tooling anywhere in the repo. Disk-only alternatives: QEMU `-snapshot` (documented in the KVM doc), or a Disk.qcow2 overlay over Disk.img. Never boot two VMs on one Disk.img: drives use file.locking=off, and a second VM corrupts APFS. vphone-cli's own 'snapshots' are stopped-state disk/SEP/NVRAM file copies.  
  _source: YahiaAngelo_vphone-linux/docs/KVM.md:116-117; run-vphone.sh:51-60; README.md:127-128; linux-create/overlay/VPhoneCommand/Firmware/VPhoneCustomFirmwareInstaller.swift:365_
- **Host requirements (x86)**: Minimum: x86_64 with 8 threads (12+ recommended), 16 GB RAM (32 recommended), a Vulkan GPU with VK_EXT_external_memory_host (only NVIDIA tested; AMD needs /dev/udmabuf), 100 GB disk on btrfs/XFS. Distros: Fedora/Debian 13+/Ubuntu 25.04+/Arch, or WSL2. No KVM needed on x86 (TCG). Also needed: /dev/shm >= MEM free, /dev/vhost-vsock read/write (modprobe vhost_vsock), vm.max_map_count >= 1048576, cargo, meson/ninja. With fewer cores use SMP=4.  
  _source: YahiaAngelo_vphone-linux/docs/SETUP.md:40-60; tools/check-host.sh:6-35_
- **KVM path**: KVM works only on an Apple Silicon Mac running Linux (Omarchy-M, linux-aurora kernel; tested on an M1 Pro with 16 GB) with the patched linux-aurora-kvm kernel. The patch adds KVM_CAP_ARM_HVC_TO_USER(253), IMPDEF_SYSREG_TO_USER(254), FAULT_TO_USER(255), TIMER_TO_USER(256), GIC_SYSREG_TO_USER(257), APPLE_FAST(258) and KVM_ARM_SET_WRITE_PROTECT. QEMU refuses a mismatched fast-path version (VR_NO_FAST=1 overrides it, slowly). Run: `ACCEL=kvm SMP=6 MEM=6G GFX=1 WINDOW=1 VSOCK=vhost CID=3 ./run-vphone.sh vms/<name>`. Host setup: udmabuf list_limit 65536 / size_limit_mb 2048, and drirc heap_memory_percent=1 for qemu-system-aarch64. The kvm/ dir holds the kernel package, its patch and KVM test tools (kvm-exits-test.c, hvc-stress, fetchtest).  
  _source: YahiaAngelo_vphone-linux/docs/KVM.md:12-22,64-117; kvm/README.md:5-14_
- **Memory/CPU**: Defaults are SMP=8 and MEM=8G. KVM uses MEM=6G and SMP=6, and the GPU stack needs about 4 GB more. new-vm.sh config.plist: 8 CPUs, 8 GiB, 1290x2796 screen.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:27-28; docs/KVM.md:16-17,108-110; docs/CREATE-ON-LINUX.md:52_
- **Apple artifacts**: Two IPSWs are needed, plus vphone-cli's release zip for the ROMs and vphoned. iPhone17,3_26.6.2_23G90_Restore.ipsw (11.3 GB) and cloudOS 26.4 beta 23E5207q (1.2 GB, the newest cloudOS with vphone600ap). The manual flow puts them in ./ipsws/. setup scripts use VSETUP_CACHE=~/.cache/vphone (firmware, GPU driver), VSETUP_RELEASE=~/vphone-setup-work/vphone-release and VSETUP_DEVICES=~/vphone-setup-work/devices. The GPU driver AppleParavirtGPUMetalIOGPUFamily.bundle is extracted with tools/gpu-driver-from-cloudos.sh. Creating a VM needs root, usbmuxd-32k, usbip, about 60 GB and about an hour.  
  _source: YahiaAngelo_vphone-linux/docs/CREATE-ON-LINUX.md:69-130; setup/lib/common.sh:13-15; README.md:119-120_
- **VM bundle layout**: The bundle holds OpenAVB.bin, OpenSEP.bin, config.plist, ecid, udid-prediction.txt, Disk.img (sparse, 64 GiB), nvram.bin (32 MiB + 16 KiB) and SEPStorage (512 KiB). Optional: serial, gfx-res, cid, Disk.qcow2.  
  _source: YahiaAngelo_vphone-linux/docs/CREATE-ON-LINUX.md:48-56; run-vphone.sh:40,94_
- **Build**: build.sh: `git submodule update --init qemu reims-vgpu metal2vulkan` (not recursive); `make -C reims-vgpu`; QEMU configure `--target-list=aarch64-softmmu --enable-pvg --enable-lzfse --enable-slirp --enable-libssh --enable-zstd --enable-nettle --enable-gnutls --enable-gtk --enable-sdl --disable-werror --disable-qom-cast-debug` with PKG_CONFIG_PATH=reims-vgpu/target/dist-vulkan/lib/pkgconfig; then `ninja -C qemu/build qemu-system-aarch64`.  
  _source: YahiaAngelo_vphone-linux/build.sh:9-36_
- **License**: Glue (scripts, tools, docs, linux-create, most of kvm/) is MIT. The QEMU fork is GPL-3.0 overall with AGPL-3.0 parts, and the KVM backend is AGPL-3.0-or-later. reims-vgpu and metal2vulkan are GPL-2.0-or-later OR LGPL-3.0-or-later. The kernel patch is GPL-2.0. Anyone distributing the QEMU binary takes on GPL-3.0/AGPL-3.0 obligations. No Apple content is shipped.  
  _source: YahiaAngelo_vphone-linux/LICENSE:1-3; docs/LICENSING.md:6-18,28-32_
- **Speed/timings**: Under TCG, vphoned answers 1-2 minutes after start and unlock comes after 3-5 minutes. A cold app launch took about 19-20 s and a warm one 4-8 s. Under KVM, vphoned answers in about 60 s. Install round trip: about 3 s on TCG, about 1 s on KVM.  
  _source: YahiaAngelo_vphone-linux/README.md:75-77,114-118; docs/KVM.md:3-6; docs/APP-DEVELOPMENT.md:7-8,40-41_

## Unknowns

- vphoned server source and the full API (vphone-cli Research/vphoned_http_api.md) are not in this repo. Methods and params above come only from client call sites, so other methods, their exact params and full response schemas are unknown. This includes `GET /v1/device`, the `device.snapshot` result, any UI/accessibility tree, text typing, open-URL and app listing.
- No UI hierarchy/accessibility-tree method or text-input RPC appears anywhere in the repo. Keyboard input is only QMP send-key qcodes to usb-kbd.
- The qemu, reims-vgpu and metal2vulkan submodules are empty in this clone. The vresearch101 device internals, the virtio-net default netdev (networking is 'untested') and whether -nic/-netdev is accepted cannot be verified.
- Whether QMP screendump returns real frames with GFX=0 or in headless GFX=1 WINDOW=0 is not verified. boot-test.sh supports WINDOW=0 and the tools screendump, but there is no explicit statement.
- Whether QEMU savevm/loadvm or migration works with apple-gfx, SEP or vhost-vsock is never mentioned. Assume unsupported.
- The exact body of the uds 'OK <n>' line (what n means) is not documented beyond the Firecracker-style form.
- The input.tap response shape, the screen.screenshot JPEG resolution/scale, and whether screen.screenshot has params (quality/format) are unknown.
- No VNC server on the host side. trollvnc appears only as an optional guest daemon that vphone-cli's CFW can inject, and its port/config is unknown.
- Running inside a nested Linux sandbox (container) needs /dev/vhost-vsock and /dev/shm sizing. Whether that works without privileges is undocumented.

## Recommendation

Build macbox's vphone backend on two transports. Do not invent a new protocol.

1) Launcher: build the QEMU argv in Rust, mirroring run-vphone.sh exactly, or simply exec run-vphone.sh with env vars (GFX=1 WINDOW=0 CID=N VSOCK=vhost MEM SMP ACCEL) and always append `-qmp unix:<run>/qmp.sock,server,nowait`. Use a per-session Disk.qcow2 overlay (or `-snapshot`) for cheap resets. That is the only 'snapshot' mechanism available. Enforce one VM per Disk.img and a unique CID per VM.

Suggested API:
- `fn launch(vm: &Path, opts: &LaunchOpts) -> Result<VmHandle>`, where LaunchOpts has smp, mem, accel (Tcg|Kvm), gfx_res, cid, vsock (Vhost|Uds), qmp_path and overlay: bool.
- `async fn wait_ready(&self, timeout) -> Result<Health>`: poll GET /v1/health for status=="ok", then RPC screen.unlock until locked==false.

2) vphoned client, HTTP/1.1 over AF_VSOCK (tokio-vsock or the vsock crate) on port 1339:
- Set SO_VM_SOCKETS_BUFFER_MAX_SIZE and SO_VM_SOCKETS_BUFFER_SIZE (level AF_VSOCK=40, opts 2 and 0) to 4 MiB before connect.
- Always send `Host: localhost` and `Connection: close`, and never shut down the write half early.
- Read headers to CRLFCRLF, then exactly Content-Length bytes.
- With VSOCK=uds: connect to the unix socket at $VSOCK_DIR/$CID.sock, write `CONNECT 1339\n` and read one line starting with `OK`.

Functions:
- `async fn rpc(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value>`: envelope {method, params, id}. Check type=="response" and map error{code,message}.
- `async fn health(&self) -> Result<Health{name,status,capabilities:Vec<String>}>`
- `async fn put_file(&self, guest_path: &str, bytes: &[u8], mode: Option<&str>) -> Result<()>`: PUT /v1/files/content?path=..&mode=..
- `async fn read_file(&self, path, limit) -> Result<Vec<u8>>`: files.read {binary:true, limit}. Do not use GET on vhost.
- `install_ipa(ipa)`: put_file to /var/root/Library/Caches/<name>.ipa, then apps.install {path}.
- `launch(bundle_id)`: apps.launch. Also `terminate`, and `uninstall(force=true)`.
- `screenshot_jpeg()`: screen.screenshot, decode result.data.
- `tap(x,y)` and `swipe(x1,y1,x2,y2,seconds,steps)` in POINTS, using device.screen for width/height.
- `button(name)`: input.button.
- `logs(process, seconds, max_lines)`: logs.syslog, with socket timeout = seconds+60.
- `crashes(bundle_id)` / `crash(path)`, `processes()`, `shutdown()`: system.shutdown {force:true}.

3) QMP client (serde_json line protocol over a UnixStream) as a fallback and for pixel-exact work:
- Handshake: read greeting, then qmp_capabilities.
- `screendump(path, "png")`.
- `tap_px(x,y)`: abs axis values scaled to 0..32767 on the 1290x2796 grid, btn left down, sleep about 120 ms, up.
- `swipe_px`: 20 interpolated moves over about 300 ms.
- `home()`: middle-button click.
- `send_key(qcodes)`.
Serialize QMP access, since it allows one client at a time.

UI tree and text typing have no vphoned support in this repo. Expose them as unsupported, or try script.eval only after checking vphone-cli's vphoned_http_api.md.

Host gating:
- For x86 the backend needs /dev/vhost-vsock, /dev/shm >= MEM, vm.max_map_count >= 1048576 and a Vulkan GPU with VK_EXT_external_memory_host (lavapipe on WSL).
- KVM only works on Apple Silicon Linux with the linux-aurora-kvm kernel. Treat KVM as optional and TCG as the default (slow: allow 1-5 minutes to unlock and 20 s cold app launches).

Licensing: macbox should talk to QEMU only as a separate process over QMP/vsock (as the MIT glue does) to avoid GPL/AGPL linkage. Do not redistribute Apple IPSWs or ROMs; download them from Apple's CDN at run time.
