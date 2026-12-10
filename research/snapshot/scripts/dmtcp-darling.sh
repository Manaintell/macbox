# D2: DMTCP on darlingserver + a Darling CLI process (root, fresh /root/.darling prefix)
export PATH=/usr/local/bin:$PATH
for p in $(pgrep -x dmtcp_coordinat); do kill -9 $p; done 2>/dev/null
rm -rf /tmp/dd && mkdir -p /tmp/dd && cd /tmp/dd
darling shutdown >/dev/null 2>&1; sleep 1
pgrep -af darlingserver | head -3 || true
dmtcp_coordinator --daemon -p 7790 --ckptdir /tmp/dd >/tmp/dd/coord.log 2>&1
t0=$(date +%s%N)
setsid dmtcp_launch --no-gzip -j -p 7790 darling shell /bin/sh -c 'i=0; while true; do i=$((i+1)); echo $i > /Volumes/SystemRoot/tmp/dd/count; /bin/sleep 0.5; done' </dev/null >/tmp/dd/launch.log 2>&1 &
for i in $(seq 120); do [ -s /tmp/dd/count ] && break; sleep 0.25; done
echo "darling_loop_up_ms=$(( ($(date +%s%N)-t0)/1000000 )) count=$(cat /tmp/dd/count 2>/dev/null)"
head -20 /tmp/dd/launch.log
pgrep -af "darlingserver|mldr" | head -5
dmtcp_command -p 7790 -s | grep -E "NUM_PEERS|RUNNING"
t0=$(date +%s%N); timeout 60 dmtcp_command -p 7790 -bc; echo "ckpt_rc=$? ckpt_ms=$(( ($(date +%s%N)-t0)/1000000 ))"
ls -la /tmp/dd/*.dmtcp 2>&1 | head; 
sleep 1; echo "count_after_ckpt=$(cat /tmp/dd/count)"; sleep 1; echo "count_after_ckpt+1s=$(cat /tmp/dd/count)"
dmtcp_command -p 7790 -s | grep -E "NUM_PEERS|RUNNING"
tail -20 /tmp/dd/launch.log
