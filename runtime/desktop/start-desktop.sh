#!/usr/bin/env bash
# start-desktop.sh - bring up the macbox Mac-style desktop on the sandbox's X display.
#
#   runtime/desktop/start-desktop.sh [start|stop|status|restart]      (default: start)
#
# start: Xvfb (if no X server is on $DISPLAY yet), a D-Bus session (xfconf), the wallpaper,
#        xfwm4 (WhiteSur-Light title bars, its own compositor off), picom (shadows + rounded
#        corners) and the menu bar + dock. Idempotent: running pieces are left alone. Prints
#        DISPLAY=..., DESKTOP_MS=... and DESKTOP_READY=1 (last line) on success.
# Env:
#   DISPLAY                  default :99
#   MACBOX_DESKTOP           mac (default) | bare (only Xvfb, the old black screen)
#   MACBOX_SCREEN            WxH for a new Xvfb (default 1512x982, a 14" MacBook's logical size;
#                            the 393x852 Simulator needs >= ~960 px of height)
#   MACBOX_XVFB_SHM          0 (default) starts Xvfb with -extension MIT-SHM (see README: Darling
#                            June-2026 debs' Mesa cannot attach to X shm, windows render black);
#                            1 keeps MIT-SHM (untested with Darling HEAD's in-process X backend;
#                            the default stays off)
#   MACBOX_DESKTOP_COMPOSITOR 1 (default) | 0 (no picom: square corners, no shadows, less CPU)
#   MACBOX_WALLPAPER         image file (default: the installed public-domain wallpaper)
#   MACBOX_SIMULATOR         1: also open the iPhone Simulator (home screen)
# Files: /tmp/macbox-desktop-<N>/{env,*.pid,*.log}; `source /tmp/macbox-desktop-99/env` gives other
# processes the D-Bus address.
set -euo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
PREFIX=${MACBOX_DESKTOP_PREFIX:-/usr/local/share/macbox-desktop}
export DISPLAY=${DISPLAY:-:99}
N=${DISPLAY#:}; N=${N%%.*}
RUN=/tmp/macbox-desktop-$N
MODE=${MACBOX_DESKTOP:-mac}
SIZE=${MACBOX_SCREEN:-1512x982}
mkdir -p "$RUN"
ms() { echo $(( $(date +%s%N) / 1000000 )); }
log() { echo "start-desktop: $*" >&2; }
alive() { [ -f "$RUN/$1.pid" ] && kill -0 "$(cat "$RUN/$1.pid")" 2>/dev/null; }
spawn() {   # name cmd... : start detached, remember the pid
	local name=$1; shift
	setsid "$@" </dev/null >"$RUN/$name.log" 2>&1 &
	echo $! >"$RUN/$name.pid"
}
x_up() { xdpyinfo >/dev/null 2>&1; }

stop() {
	for p in shell picom xfwm4 simulator dbus; do
		if alive "$p"; then kill "$(cat "$RUN/$p.pid")" 2>/dev/null || true; fi
		rm -f "$RUN/$p.pid"
	done
	if [ "${1:-}" = --all ] && alive xvfb; then kill "$(cat "$RUN/xvfb.pid")"; rm -f "$RUN/xvfb.pid"; fi
}

status() {
	for p in xvfb dbus xfwm4 picom shell simulator; do
		if alive "$p"; then echo "$p running pid $(cat "$RUN/$p.pid")"; else echo "$p stopped"; fi
	done
	x_up && echo "X $DISPLAY up $(xdpyinfo | awk '/dimensions/{print $2}')" || echo "X $DISPLAY down"
	x_up && echo "compositor $(python3 "$HERE/lib/mbtool.py" cm-owner 2>/dev/null || echo ?)"
}

start() {
	local t0; t0=$(ms)
	# -- X server ------------------------------------------------------------------------
	if ! x_up; then
		local shm=(-extension MIT-SHM)
		[ "${MACBOX_XVFB_SHM:-0}" = 1 ] && shm=()
		spawn xvfb Xvfb "$DISPLAY" -screen 0 "${SIZE}x24" -dpi 96 -nolisten tcp "${shm[@]}"
		for _ in $(seq 1 100); do x_up && break; sleep 0.03; done
		x_up || { log "Xvfb on $DISPLAY did not start ($(tail -3 "$RUN/xvfb.log"))"; exit 1; }
	fi
	echo "DISPLAY=$DISPLAY"
	if [ "$MODE" = bare ]; then echo "DESKTOP_MS=$(( $(ms) - t0 ))"; echo DESKTOP_READY=1; return 0; fi
	local geom; geom=$(xdpyinfo | awk '/dimensions/{print $2}')
	local W=${geom%x*} H=${geom#*x}

	# -- session bus (xfwm4 reads its settings through xfconfd) --------------------------------
	if ! alive dbus; then
		dbus-launch --sh-syntax >"$RUN/dbus.sh"
		# shellcheck disable=SC1091
		. "$RUN/dbus.sh"
		echo "$DBUS_SESSION_BUS_PID" >"$RUN/dbus.pid"
	else
		. "$RUN/dbus.sh"
	fi
	export DBUS_SESSION_BUS_ADDRESS
	printf 'export DISPLAY=%s\nexport DBUS_SESSION_BUS_ADDRESS=%q\n' "$DISPLAY" "$DBUS_SESSION_BUS_ADDRESS" >"$RUN/env"
	export NO_AT_BRIDGE=1 GDK_BACKEND=x11 GTK_THEME=${GTK_THEME:-WhiteSur-Light}

	# -- wallpaper -------------------------------------------------------------------------
	local wall=${MACBOX_WALLPAPER:-$PREFIX/wallpaper.jpg} scaled
	if [ -z "${MACBOX_WALLPAPER:-}" ] && [ -f "$PREFIX/wallpaper-${W}x${H}.png" ]; then
		scaled=$PREFIX/wallpaper-${W}x${H}.png
	else
		scaled=${XDG_CACHE_HOME:-$HOME/.cache}/macbox-desktop/wallpaper-$(echo "$wall" | md5sum | cut -c1-8)-${W}x${H}.png
		[ -f "$scaled" ] || python3 "$HERE/lib/mbtool.py" wallpaper "$wall" "$W" "$H" "$scaled" 2>/dev/null || scaled=
	fi
	if [ -n "$scaled" ]; then hsetroot -center "$scaled" >/dev/null 2>&1 || true
	else hsetroot -solid '#3b6ea8' >/dev/null 2>&1 || true; fi

	# -- window manager, compositor, menu bar + dock (in parallel) --------------------------
	alive xfwm4 || spawn xfwm4 xfwm4 --compositor=off
	if [ "${MACBOX_DESKTOP_COMPOSITOR:-1}" = 1 ]; then
		alive picom || spawn picom picom --config "$HERE/config/picom.conf"
	fi
	alive shell || spawn shell python3 "$HERE/shell/macbox-shell.py" ${scaled:+--wallpaper "$scaled"}
	local want=(--wm --names macbox-menubar,macbox-dock)
	[ "${MACBOX_DESKTOP_COMPOSITOR:-1}" = 1 ] && want+=(--cm)
	if ! python3 "$HERE/lib/mbtool.py" wait "${want[@]}" --timeout 15; then
		for p in xfwm4 picom shell; do alive "$p" || { log "$p died:"; tail -5 "$RUN/$p.log" >&2; }; done
		exit 1
	fi
	if [ "${MACBOX_SIMULATOR:-0}" = 1 ] && ! alive simulator; then
		spawn simulator python3 "$HERE/simulator/simulator.py" ${scaled:+--wallpaper "$scaled"}
	fi
	echo "DESKTOP_MS=$(( $(ms) - t0 ))"
	echo "DESKTOP_READY=1"
}

case "${1:-start}" in
	start) start ;;
	stop) stop "${2:-}" ;;
	restart) stop; start ;;
	status) status ;;
	*) sed -n '2,25p' "$0"; exit 1 ;;
esac
