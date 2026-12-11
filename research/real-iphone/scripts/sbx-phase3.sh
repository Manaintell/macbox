#!/bin/bash
# vhost-user rebuild + userspace vsock test + vresearch101 DFU smoke test (no Apple files:
# OpenAVB/OpenSEP are vphone-cli's open-source ROMs). Logs to ~/out/phase3.log.
set -u
O=~/out; exec >> $O/phase3.log 2>&1
V=/opt/vphone-linux; F=$V/qemu/build/qemu-system-aarch64
. ~/.cargo/env
echo "=== [a] rebuild with vhost-user"
s=$(date +%s)
(cd $V/qemu/build && meson configure -Dvhost_user=enabled >/dev/null && ninja qemu-system-aarch64 qemu-img 2>&1 | tail -n 2)
echo "REBUILD_SECONDS=$(( $(date +%s) - s ))"
$F -device help | grep -i vsock; sha256sum $F
echo "=== [b] vhost-device-vsock"
s=$(date +%s); cargo install --locked vhost-device-vsock 2>&1 | tail -n 2; echo "INSTALL_SECONDS=$(( $(date +%s) - s ))"
vhost-device-vsock --version
echo "=== [c] userspace vsock test"
rm -f /tmp/vhu.sock /tmp/vm3.vsock
vhost-device-vsock --vm guest-cid=3,socket=/tmp/vhu.sock,uds-path=/tmp/vm3.vsock > /tmp/vhd.log 2>&1 &
VHD=$!; sleep 2
$F -M virt -cpu max -smp 2 -m 1024 -object memory-backend-memfd,id=mem,size=1024M,share=on -machine memory-backend=mem \
  -chardev socket,id=vc,path=/tmp/vhu.sock -device vhost-user-vsock-pci,chardev=vc \
  -nographic -no-reboot -kernel ~/gout/linux -initrd ~/gout/initramfs.cpio.gz \
  -append "console=ttyAMA0 quiet loglevel=1 rdinit=/init mode=vsock" > /tmp/vsock-guest.log 2>&1 &
Q=$!
for i in $(seq 60); do grep -q VSOCK_LISTEN /tmp/vsock-guest.log && break; sleep 1; done
cat /tmp/vsock-guest.log | head -n 5
python3 ~/vsock-user-test.py /tmp/vm3.vsock 1339
python3 ~/vsock-user-test.py /tmp/vm3.vsock 1339 | tail -n 1
kill $Q $VHD; wait 2>/dev/null; tail -n 5 /tmp/vhd.log
echo "=== [d] vresearch101 DFU smoke (OpenAVB/OpenSEP from vphone-cli 2.17.1 release)"
mkdir -p ~/rel && cd ~/rel
curl -fsSL -o VPhone.zip https://github.com/Lakr233/vphone-cli/releases/download/2.17.1/VPhone-2.17.1.zip
sha256sum VPhone.zip; ls -l VPhone.zip
unzip -l VPhone.zip | grep -v -E '/$' | awk '{print $4}' | grep -i -E 'Resources/(Open|guest)|LICENSE' | head -n 20
echo "--- whole zip: file types by extension"; unzip -l VPhone.zip | awk '{print $4}' | sed -n 's/.*\.\([A-Za-z0-9]*\)$/\1/p' | sort | uniq -c | sort -rn | head -n 15
unzip -o -q VPhone.zip '*OpenAVB*' '*OpenSEP*' -d x
find x -type f | head; mkdir -p $V/OpenAVB $V/OpenSEP
cp "$(find x -type f -name OpenAVB.bin | head -n 1)" $V/OpenAVB/OpenAVB.bin
cp "$(find x -type f -name OpenSEP.bin | head -n 1)" $V/OpenSEP/OpenSEP.bin
sha256sum $V/OpenAVB/OpenAVB.bin $V/OpenSEP/OpenSEP.bin
cd $V && rm -rf vms/smoke && tools/new-vm.sh vms/smoke && ls -la vms/smoke
s=$(date +%s.%N)
(GFX=0 CID=0 SMP=2 MEM=2G timeout 90 ./run-vphone.sh vms/smoke -qmp unix:/tmp/smoke-qmp.sock,server=on,wait=off -display none > /tmp/smoke-serial.log 2> /tmp/smoke-stderr.log &)
sleep 45
python3 - <<'PY'
import json, socket
s = socket.socket(socket.AF_UNIX); s.connect("/tmp/smoke-qmp.sock"); f = s.makefile("rw")
def cmd(c, **a):
    f.write(json.dumps({"execute": c, "arguments": a} if a else {"execute": c}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r: return r
print(f.readline().strip()[:120]); print(cmd("qmp_capabilities"))
print("status", cmd("query-status")); print("cpus", str(cmd("query-cpus-fast"))[:300])
print("screendump", cmd("screendump", filename="/tmp/smoke.ppm"))
PY
ls -l /tmp/smoke.ppm 2>&1
echo "--- serial"; head -c 4000 /tmp/smoke-serial.log; echo; echo "--- stderr"; head -c 2000 /tmp/smoke-stderr.log
pkill -f "vms/smoke" ; sleep 2
# Leave nothing from the vphone-cli release behind (it must never end up in a template or snapshot).
rm -rf $V/vms/smoke ~/rel $V/OpenAVB $V/OpenSEP
touch $O/P3DONE
