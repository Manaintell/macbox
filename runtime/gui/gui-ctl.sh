#!/usr/bin/env bash
# gui-ctl.sh - observe and drive Darling GUI apps on a headless X server.
# All input goes through XTEST (xdotool without --window), which toolkits treat
# like real hardware input. There is no window manager: click a control to focus it.
#
#   gui-ctl.sh windows                     list visible top-level windows (id geometry name)
#   gui-ctl.sh wait <title-regex> [sec]    wait for a visible window, print its id
#   gui-ctl.sh screenshot <out.png> [wid]  whole screen, or one window (id from `windows`)
#   gui-ctl.sh click <x> <y> [button]      move + click at screen coordinates (button 1 default)
#   gui-ctl.sh click-in <wid> <x> <y>      click at coordinates relative to a window
#   gui-ctl.sh type <text>                 type text into the focused control
#   gui-ctl.sh key <keysym>...             e.g. Return BackSpace ctrl+a Tab
#   gui-ctl.sh diff <a.png> <b.png>        number of differing pixels (0 = identical)
#   gui-ctl.sh stats                       RSS / CPU of Xvfb, darlingserver and Darling processes
#   gui-ctl.sh kill <path-regex>           stop Darling apps whose Darling-side path matches
# Env: DISPLAY (default :99)
set -euo pipefail
export DISPLAY=${DISPLAY:-:99}
cmd=${1:-}; shift || true

case "$cmd" in
  windows)
    for w in $(xdotool search --onlyvisible --name '' 2>/dev/null); do
      eval "$(xdotool getwindowgeometry --shell "$w")"
      printf '0x%x %sx%s+%s+%s %s\n' "$w" "$WIDTH" "$HEIGHT" "$X" "$Y" "$(xdotool getwindowname "$w")"
    done ;;
  wait)
    t=${2:-60}; end=$(( $(date +%s) + t ))
    while [ "$(date +%s)" -lt "$end" ]; do
      w=$(xdotool search --onlyvisible --name "$1" 2>/dev/null | head -1 || true)
      [ -n "$w" ] && { printf '0x%x\n' "$w"; exit 0; }
      sleep 0.1
    done
    echo "timeout waiting for window '$1'" >&2; exit 2 ;;
  screenshot)
    out=$1; win=${2:-root}
    import -window "$win" "$out"
    identify -format '%f %wx%h colors=%k\n' "$out" ;;
  click)
    xdotool mousemove "$1" "$2" click "${3:-1}" ;;
  click-in)
    eval "$(xdotool getwindowgeometry --shell "$1")"
    xdotool mousemove $(( X + $2 )) $(( Y + $3 )) click 1 ;;
  type)
    xdotool type --delay 30 -- "$*" ;;
  key)
    xdotool key "$@" ;;
  diff)
    compare -metric AE "$1" "$2" null: 2>&1 || true; echo ;;
  stats)
    # Darling processes all run the Linux loader `mldr` (their /proc/<pid>/exe), so they are
    # found by exe rather than by name (their argv shows macOS paths like /usr/sbin/iokitd).
    echo "# pid rss_kb %cpu exe | args"
    tot=0
    for d in /proc/[0-9]*; do
      exe=$(readlink "$d/exe" 2>/dev/null || true)
      case "$exe" in *mldr*|*darlingserver*|*Xvfb*|*/darling) ;; *) continue;; esac
      pid=${d#/proc/}
      line=$(ps -o rss=,pcpu=,args= -p "$pid" 2>/dev/null) || continue
      echo "$pid $line" | awk -v e="$exe" '{rss=$2; cpu=$3; $1=$2=$3=""; printf "%s %s %s %s |%s\n", PID, rss, cpu, e, $0}' PID="$pid"
      tot=$(( tot + $(echo "$line" | awk '{print $1}') ))
    done
    echo "# total_rss_mb $(( tot / 1024 ))"
    free -m | sed -n '1,2p' ;;
  kill)
    pkill -f "^(/Volumes/SystemRoot)?$1" || true ;;
  *) sed -n '2,20p' "$0"; exit 1 ;;
esac
