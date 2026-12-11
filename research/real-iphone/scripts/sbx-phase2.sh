#!/bin/bash
# TCG measurements in the build sandbox. Writes ~/out/phase2.jsonl and ~/out/phase2.log.
set -u
O=~/out; exec >> $O/phase2.log 2>&1
F=/opt/vphone-linux/qemu/build/qemu-system-aarch64; U=/usr/bin/qemu-system-aarch64
B=~/tcg-bench.py; J=$O/phase2.jsonl
echo "=== devices"; $F -device help 2>&1 | grep -i -E "vsock|vhost-user" ; $F -machine help | head -5; $U --version | head -1
echo "=== native coremark"
~/gout/coremark-x86 0x0 0x0 0x66 0 7 1 2000 | grep -E "Iterations/Sec|Total time"
s=$(date +%s.%N); for i in $(seq 8); do ~/gout/coremark-x86 0x0 0x0 0x66 0 7 1 2000 > /tmp/n$i.txt & done; wait; echo "native par8 wall $(echo "$(date +%s.%N) - $s" | bc)"; grep -h Iterations/Sec /tmp/n*.txt
echo "=== tcg"
python3 $B $F fork-max >> $J
VPHONE_XPAGE_LINKS=1 VPHONE_RET_PREFETCH=2 QEMU_TLB_UNSYNCED=2 VPHONE_TLB_RANGE_PAGES=1 python3 $B $F fork-max-vphoneenv -accel tcg,tb-size=1024 >> $J
python3 $B $U upstream-max >> $J
CPU=max,pauth-impdef=on python3 $B $U upstream-max-pauthimpdef >> $J
CPU=neoverse-v1 python3 $B $F fork-neoverse-v1 >> $J
SMP=1 PAR=1 python3 $B $F fork-max-smp1 >> $J
cat $J
touch $O/P2DONE
