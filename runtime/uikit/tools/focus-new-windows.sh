#!/usr/bin/env bash
# focus-new-windows.sh - give X11 input focus to each newly mapped top-level window.
#
# There is no window manager on the macbox Xvfb display. Darling's June-2026 AppKit (Cocotron
# c8d38d16) makes a window key only when X11 reports FocusIn; its -makeKey is ensureMapped +
# XRaiseWindow and never asks for focus, and nothing else gives it (X's default focus is
# PointerRoot). So -[UIWindow makeKeyAndVisible] never yields a key window and UIWindowScene's
# keyWindow stays nil. This helper does the one thing a window manager would: XSetInputFocus
# (xdotool windowfocus) on every window when it first becomes visible. It does not move, decorate
# or restack windows, so screen coordinates are unchanged.
#   focus-new-windows.sh start|stop|status       (DISPLAY, default :99)
set -euo pipefail
export DISPLAY=${DISPLAY:-:99}
PIDF=/tmp/macbox-focus-new-windows${DISPLAY#:}.pid
case "${1:-start}" in
	start)
		if [ -f "$PIDF" ] && kill -0 "$(cat "$PIDF")" 2>/dev/null; then exit 0; fi
		# "seen" is the visible set of the previous poll, so a window id that the X server reuses
		# for a later client (ids are per-client ranges and get recycled) counts as new again.
		( seen=" $(xdotool search --onlyvisible --name '' 2>/dev/null | tr '\n' ' ')"
		  while :; do
			now=" "
			for w in $(xdotool search --onlyvisible --name '' 2>/dev/null); do
				now="$now$w "
				case "$seen" in *" $w "*) ;; *) xdotool windowfocus "$w" 2>/dev/null || true ;; esac
			done
			seen=$now
			sleep 0.05
		  done ) </dev/null >/dev/null 2>&1 &
		echo $! > "$PIDF"; disown || true ;;
	stop) [ -f "$PIDF" ] && kill "$(cat "$PIDF")" 2>/dev/null; rm -f "$PIDF" ;;
	status) [ -f "$PIDF" ] && kill -0 "$(cat "$PIDF")" 2>/dev/null && echo running || echo stopped ;;
esac
