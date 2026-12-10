# D1 final: DMTCP Xvfb + xmessage; checkpoint, kill, restore 3x from zstd images, prove input each time
export PATH=/usr/local/bin:$PATH
for p in $(pgrep -f 'Xvfb :98') $(pgrep -x dmtcp_coordinat) $(pgrep -x xmessage); do kill -9 $p; done 2>/dev/null; sleep 0.5
rm -rf /tmp/dx /tmp/.X11-unix/X98 /tmp/.X98-lock; mkdir -p /tmp/dx && cd /tmp/dx
export DISPLAY=:98
dmtcp_coordinator --daemon -p 7781 --ckptdir /tmp/dx >/tmp/dx/coord.log 2>&1
t0=$(date +%s%N)
setsid dmtcp_launch --no-gzip -j -p 7781 Xvfb :98 -screen 0 800x600x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/dx/xvfb.log 2>&1 &
for i in $(seq 100); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.05; done
setsid dmtcp_launch --no-gzip -j -p 7781 sh -c 'DISPLAY=$ORIG_DISPLAY exec xmessage -name dmtcpclient -geometry 300x120+10+10 -buttons okay:0 -print "state before checkpoint"' </dev/null >/tmp/dx/client.log 2>&1 &
for i in $(seq 100); do xdotool search --name dmtcpclient >/dev/null 2>&1 && break; sleep 0.05; done
echo "cold_xvfb_plus_client_ms=$(( ($(date +%s%N)-t0)/1000000 ))"
ps -o rss=,comm= -C Xvfb,xmessage
t0=$(date +%s%N); dmtcp_command -p 7781 -bc; echo "ckpt_rc=$? ckpt_ms=$(( ($(date +%s%N)-t0)/1000000 ))"
du -ch /tmp/dx/*.dmtcp | tail -1
t0=$(date +%s%N); for f in /tmp/dx/*.dmtcp; do zstd -q -3 -T0 -f --rm "$f" -o "$f.zst"; done; echo "zstd3_ms=$(( ($(date +%s%N)-t0)/1000000 ))"; du -ch /tmp/dx/*.zst | tail -1
dmtcp_command -p 7781 -k; sleep 1; pgrep -f "Xvfb :98" >/dev/null || echo "originals killed"
for round in 1 2 3; do
  rm -rf /tmp/dx/r && mkdir -p /tmp/dx/r
  t0=$(date +%s%N)
  for f in /tmp/dx/*.zst; do zstd -q -d -f "$f" -o /tmp/dx/r/$(basename "$f" .zst); done
  t1=$(date +%s%N)
  setsid dmtcp_restart -j -p 7781 /tmp/dx/r/*.dmtcp </dev/null >/tmp/dx/restart$round.log 2>&1 &
  ok=no; for i in $(seq 400); do xdotool search --name dmtcpclient >/dev/null 2>&1 && { ok=yes; break; }; sleep 0.02; done
  t2=$(date +%s%N)
  : > /tmp/dx/client.log
  xdotool mousemove 30 117 click 1   # the "okay" button
  for i in $(seq 100); do grep -q okay /tmp/dx/client.log && break; sleep 0.02; done
  t3=$(date +%s%N)
  echo "round=$round decompress_ms=$(( (t1-t0)/1000000 )) restore_to_window=$ok ms=$(( (t2-t1)/1000000 )) click_to_reaction_ms=$(( (t3-t2)/1000000 )) client_printed=[$(cat /tmp/dx/client.log)] mem_used_mb=$(free -m | awk 'NR==2{print $3}')"
  dmtcp_command -p 7781 -k >/dev/null 2>&1; sleep 1
done
