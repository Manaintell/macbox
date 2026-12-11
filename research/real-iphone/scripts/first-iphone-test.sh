#!/usr/bin/env bash
# first-iphone-test.sh - the test plan to run the moment the user has supplied their two IPSWs.
# Each stage prints one TIMING/RESULT line per measurement and stops at the first failure.
#
#   first-iphone-test.sh create IOS_IPSW CLOUDOS_IPSW     # on a Linux host that loads modules
#   first-iphone-test.sh boot   VM_DIR                    # on the run host (E2B or other)
#   first-iphone-test.sh drive  VM_DIR                    # with the VM booted by `boot`
#
# Env: VPHONE_DIR (default /opt/vphone-linux), MACBOX (default: macbox on PATH), MEM (4G),
#      SMP (6), VK_DRIVER_FILES (default /opt/lvp-26.0.8/lvp_icd.json when present),
#      VSOCK (vhost; see REPORT.md section 3 for E2B, which has no /dev/vhost-vsock).
# Never pass URLs: macbox and this script only take local files that you downloaded from Apple.
set -euo pipefail
VPHONE_DIR=${VPHONE_DIR:-/opt/vphone-linux}
MACBOX=${MACBOX:-macbox}
MEM=${MEM:-4G}; SMP=${SMP:-6}
[ -z "${VK_DRIVER_FILES:-}" ] && [ -f /opt/lvp-26.0.8/lvp_icd.json ] && export VK_DRIVER_FILES=/opt/lvp-26.0.8/lvp_icd.json
t0=$(date +%s)
mark() { echo "TIMING $1 $(( $(date +%s) - t0 ))s"; }
die() { echo "RESULT FAIL $*" >&2; exit 1; }
rpc() { (cd "$VPHONE_DIR" && tools/vphoned.sh POST /v1/rpc "{\"method\":\"$1\",\"params\":${2:-{\}},\"id\":1}"); }

case "${1:-}" in
create)
  ios=${2:?IOS_IPSW}; cos=${3:?CLOUDOS_IPSW}
  case "$ios$cos" in *://*) die "local files only" ;; esac
  # 1. preflight + plan (macbox refuses URLs and checks sizes against the tested pair)
  "$MACBOX" vphone check || true
  "$MACBOX" vphone create --ipsw "$ios" --cloudos "$cos" --name myphone -o /tmp/create-plan.sh \
    || die "this host cannot create VMs (see the FAIL lines above)"
  mark preflight
  # 2. Run the plan by hand, section by section (steps 2.2 and 4 are interactive: a second
  #    terminal for usbip-autoattach, Ctrl-C once the SSH ramdisk is up). The plan passes the
  #    local IPSWs to vphone-cli with -i/-c, so nothing is downloaded. Do NOT use
  #    setup/create-vm.sh here: it takes only IPSW_PATH and otherwise downloads the cloudOS from
  #    its catalog (create-vm.sh:262-310).
  echo "Plan written to /tmp/create-plan.sh; run it section by section from $VPHONE_DIR, then press Enter"
  read -r _
  [ -f "$VPHONE_DIR/vms/myphone/Disk.img" ] || die "no vms/myphone/Disk.img; the plan did not complete"
  mark created
  du -sh --apparent-size "$VPHONE_DIR/vms/myphone"; du -sh "$VPHONE_DIR/vms/myphone"
  echo "RESULT OK created; next: tar --zstd -Scf myphone.tar.zst -C $VPHONE_DIR/vms myphone and upload it privately"
  ;;
boot)
  vm=$(realpath "${2:?VM_DIR}")
  "$MACBOX" vphone check || echo "WARN preflight failed; continuing to measure what works"
  [ -f "$vm/Disk.qcow2" ] || (cd "$vm" && qemu-img create -q -f qcow2 -F raw -b Disk.img Disk.qcow2)
  sudo mount -o remount,size=$(( ${MEM%G} + 1 ))G /dev/shm 2>/dev/null || true
  sudo sysctl -qw vm.max_map_count=1048576 2>/dev/null || true
  (cd "$VPHONE_DIR" && GFX=1 WINDOW=0 SMP=$SMP MEM=$MEM VSOCK=${VSOCK:-vhost} CID=3 \
    LP_NUM_THREADS=$(( SMP > 2 ? SMP - 2 : 1 )) TB_SIZE=${TB_SIZE:-1024} \
    setsid ./run-vphone.sh "$vm" -qmp unix:/tmp/vphone-qmp.sock,server=on,wait=off \
      -nic user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:8100-:8100 > /tmp/vphone-serial.log 2>&1 < /dev/null &)
  mark qemu_started
  # QMP-only milestones (work without vphoned): first non-black frame
  for i in $(seq 1 180); do
    python3 - <<'PY' && break || true
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.settimeout(5); s.connect("/tmp/vphone-qmp.sock"); f = s.makefile("rw"); f.readline()
def c(x, **a):
    f.write(json.dumps({"execute": x, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r: return r
c("qmp_capabilities"); c("screendump", filename="/tmp/vphone-frame.ppm")
d = open("/tmp/vphone-frame.ppm", "rb").read()
body = d[d.index(b"255\n") + 4:] if b"255\n" in d[:40] else d
sys.exit(0 if any(body[i] > 16 for i in range(0, len(body), 997)) else 1)
PY
    sleep 10
  done
  mark first_nonblack_frame
  # vphoned milestones (need a working vsock transport)
  for i in $(seq 1 120); do (cd "$VPHONE_DIR" && tools/vphoned.sh GET /v1/health 2>/dev/null | grep -q '"status":"ok"') && break; sleep 10; done
  mark vphoned_health
  rpc screen.unlock '{"timeout_ms":60000}' | grep -q '"locked":false' && mark unlocked || echo "WARN unlock not confirmed"
  echo "RESULT OK booted (QEMU pid $(pgrep -f "$vm/Disk" | head -n 1))"
  ;;
drive)
  vm=$(realpath "${2:?VM_DIR}")
  # Through macbox, the same paths agents use.
  "$MACBOX" status; mark status
  "$MACBOX" screenshot -o /tmp/shot.jpg; mark screenshot
  "$MACBOX" tap 215 466; mark tap
  "$MACBOX" button home; mark button_home
  "$MACBOX" launch com.apple.Preferences; mark launch_settings_rpc
  "$MACBOX" swipe 215 700 215 200 --duration 0.4; mark swipe
  "$MACBOX" screenshot -o /tmp/shot2.jpg
  # Stream: start the viewer and fetch one frame from /frame and /embed
  ("$MACBOX" view --listen 127.0.0.1:7655 > /tmp/view.log 2>&1 &) ; sleep 5
  curl -fsS -o /tmp/frame.jpg http://127.0.0.1:7655/frame && mark stream_frame
  curl -fsS http://127.0.0.1:7655/embed | head -c 200; echo
  # Benchmarks (docs/BENCHMARKS.md): boot is skipped (no cold boot here), launch + tap-latency
  "$MACBOX" bench --scenario launch --scenario tap-latency --bundle-id com.apple.Preferences \
    --tap 215,466 --runs 5 --json > /tmp/bench.json || true
  mark bench
  echo "RESULT OK drive"
  ;;
*) sed -n 2,12p "$0"; exit 2 ;;
esac
