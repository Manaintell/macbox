export PATH=/usr/local/bin:$PATH DISPLAY=:98
dmtcp_command -p 7781 -k >/dev/null 2>&1; sleep 1
for p in $(pgrep -f 'Xvfb :98'); do kill -9 $p; done 2>/dev/null; sleep 0.5
setsid dmtcp_restart -j -p 7781 /tmp/dx/r/*.dmtcp </dev/null >/tmp/dx/restart9.log 2>&1 &
for i in $(seq 400); do xdotool search --name dmtcpclient >/dev/null 2>&1 && break; sleep 0.02; done
sleep 0.3
dmtcp_command -p 7781 -s | grep NUM_PEERS
ps -eo pid,comm,args | grep -i "xmessage\|mtcp" | grep -v grep | head
echo "before click windows: $(xdotool search --name dmtcpclient | wc -l)"
t0=$(date +%s%N); xdotool mousemove 30 117 click 1
for i in $(seq 100); do xdotool search --name dmtcpclient >/dev/null 2>&1 || break; sleep 0.02; done
echo "after click windows: $(xdotool search --name dmtcpclient | wc -l) reaction_ms=$(( ($(date +%s%N)-t0)/1000000 ))"
dmtcp_command -p 7781 -s | grep NUM_PEERS
od -c /tmp/dx/client.log | head -3
