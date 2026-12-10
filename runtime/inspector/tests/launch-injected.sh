#!/usr/bin/env bash
# launch-injected.sh -- start a Mac app under Darling with libmacbox_inspector.dylib injected,
# then wait until the inspector answers a ping.
#
# Usage: launch-injected.sh <exe | App.app> <dylib> <socket (Linux path)> <log> [app args...]
# Env:   DISPLAY (required for GUI apps), INSPECTOR_WAIT (seconds, default 60)
# Prints the ping response on success; exit 1 on timeout (and tails the log).
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
[ $# -ge 4 ] || { sed -n '2,9p' "$0" >&2; exit 2; }
app=$1 dylib=$2 sock=$3 log=$4; shift 4
if [ -d "$app/Contents/MacOS" ]; then
  exe=$(grep -A1 '<key>CFBundleExecutable</key>' "$app/Contents/Info.plist" | sed -n 's:.*<string>\(.*\)</string>.*:\1:p' | head -1)
  app="$app/Contents/MacOS/$exe"
fi
d() { echo "/Volumes/SystemRoot$(realpath -m "$1")"; }   # Linux path -> Darling path
rm -f "$sock"
mkdir -p "$(dirname "$sock")"
# Same launch shape as runtime/gui/run-gui-app.sh; the env is exported inside Darling's shell.
setsid darling shell /bin/sh -c 'export MESA_SHADER_CACHE_DISABLE=true DYLD_INSERT_LIBRARIES="$1" MACBOX_INSPECTOR_SOCKET="$2"; shift 2; exec "$@"' \
  sh "$(d "$dylib")" "$(d "$sock")" "$(d "$app")" "$@" </dev/null >"$log" 2>&1 &
deadline=$(( $(date +%s) + ${INSPECTOR_WAIT:-60} ))
while [ "$(date +%s)" -lt "$deadline" ]; do
  if [ -S "$sock" ] && out=$(python3 "$here/../macbox_inspect.py" -s "$sock" --timeout 3 ping 2>/dev/null); then
    echo "$out"; exit 0
  fi
  sleep 0.2
done
echo "launch-injected: no inspector answer on $sock; log:" >&2
tail -20 "$log" >&2
exit 1
