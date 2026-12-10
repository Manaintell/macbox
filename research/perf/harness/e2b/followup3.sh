#!/bin/bash
# follow-up 3: clean resources, darlingserver idle CPU, cold-boot tiers n=20, click registration vs field length
set -u
MB=~/bin/macbox; L=/tmp/macbox-darling-$(id -u)/apps/dev.macbox.demo.log; R=/tmp/res3; mkdir -p $R
now() { echo ${EPOCHREALTIME/./}; }
cnt() { local n; n=$(grep -c button-click $L 2>/dev/null); echo ${n:-0}; }
echo "== darlingserver idle, no Xvfb, no app"
sudo python3 /tmp/resources.py 20 ds_idle_noapp $R/res_ds_idle_noapp.json
echo "== boot tiers n=20"
$MB --backend darling shutdown >/dev/null 2>&1
for i in $(seq 1 21); do /usr/bin/darling shutdown </dev/null >/dev/null 2>&1; sleep 1
  s=$(now); $MB --backend darling boot >/dev/null 2>&1; e=$(now); ((i>1)) && echo "boot_container_stopped $(( (e-s) ))e-3" >>$R/boot.txt
  $MB --backend darling shutdown >/dev/null 2>&1; done
cp -a ~/.darling /tmp/dbak
for i in $(seq 1 21); do /usr/bin/darling shutdown </dev/null >/dev/null 2>&1; sleep 1; rm -rf ~/.darling
  s=$(now); PATH=/usr/bin:/bin $MB --backend darling boot >/dev/null 2>&1; e=$(now); ((i>1)) && echo "boot_first_ever_prefix $(( (e-s) ))e-3" >>$R/boot.txt
  $MB --backend darling shutdown >/dev/null 2>&1; done
/usr/bin/darling shutdown </dev/null >/dev/null 2>&1; sleep 1; rm -rf ~/.darling; cp -a /tmp/dbak ~/.darling
echo "== app idle, empty field"
$MB --backend darling boot >/dev/null; $MB --backend darling install /tmp/demo/MacboxDemo.app >/dev/null; $MB --backend darling launch dev.macbox.demo >/dev/null
until grep -q window-shown $L; do sleep 0.05; done; sleep 3
export DISPLAY=$(grep -o '"display": *"[^"]*"' /tmp/macbox-darling-$(id -u)/state.json | sed 's/.*"\(:[0-9]*\)"/\1/')
sudo python3 /tmp/resources.py 20 idle_app_empty_field $R/res_idle_clean.json
echo "== clean active loop (field cleared each iteration)"
( for i in $(seq 1 60); do xdotool mousemove 280 507 click --delay 0 1 key ctrl+a BackSpace
    $MB --backend darling screenshot -o /tmp/r.png; $MB --backend darling tap 280 507; $MB --backend darling type hello; done >/dev/null 2>&1 ) & lp=$!
sleep 2; sudo python3 /tmp/resources.py 15 active_loop_clean $R/res_active_clean.json; kill $lp 2>/dev/null; wait $lp 2>/dev/null
echo "== click registration vs field length (default CLI tap, 10 s wait)"
xdotool mousemove 280 507 click --delay 0 1 key ctrl+a BackSpace; sleep 0.5; have=0
for n in 0 100 500 1000 4000; do
  xdotool mousemove 280 507 click --delay 0 1; sleep 0.2
  add=$((n-have)); ((add>0)) && xdotool type --delay 1 -- "$(printf 'a%.0s' $(seq 1 $add))"; have=$n; sleep 2
  ok=0; lat=()
  for i in $(seq 1 10); do c=$(cnt); s=$(now); $MB --backend darling tap 550 507 >/dev/null
    until (( $(cnt) > c )) || (( $(now) - s > 10000000 )); do sleep 0.005; done; e=$(now)
    (( $(cnt) > c )) && { ok=$((ok+1)); lat+=($(( (e-s)/1000 ))); }
    xdotool mousemove 280 507 click --delay 0 1; sleep 0.3   # refocus the field (keeps the caret blinking)
  done
  echo "CLICKLEN chars=$n registered=$ok/10 latency_ms=${lat[*]}" | tee -a $R/clicklen.txt
done
cat $R/boot.txt | awk '{a[$1]=a[$1]" "int($2)} END{for(k in a) print k":"a[k]}'
echo FU3_DONE
