#!/usr/bin/env bash
# run-uikit-app.sh - launch a UIKit app under Darling on the headless X display.
#
#   run-uikit-app.sh [run-gui-app.sh options] <App.app | executable> [args...]
#
# Accepts a flat iOS bundle (App.app/Info.plist + App.app/<CFBundleExecutable>), a macOS-style
# bundle (Contents/MacOS), or a bare Mach-O. If any x86_64 Mach-O in it is tagged as an
# iOS-simulator build (LC_BUILD_VERSION platform 7), the bundle is copied to
# /tmp/macbox-uikit-run/ and the copy is retagged as Mac Catalyst with tools/macbox-sim-retag.py
# (a test-build-only transform; see that file). The original is never modified.
# Also starts tools/focus-new-windows.sh (key windows without a window manager). UIKit itself
# reports [UIScreen mainScreen].bounds as the 393x852-point device screen of runtime/desktop's
# Simulator, with safe-area insets {54,0,34,0} for full-screen windows (MACBOX_UIKIT_SCREEN=WxH
# for another size, =native for the X screen; MACBOX_UIKIT_SAFE_AREA=T,L,B,R). When no X server
# is running it starts Xvfb at MACBOX_XVFB_SCREEN (default 1280x1024, tall enough for an 852-point
# window and its title bar).
# Output: the machine-readable lines of runtime/gui/run-gui-app.sh (WINDOW_ID=... last).
set -euo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)   # resolve /usr/local/bin symlinks
GUI=${MACBOX_GUI_DIR:-$HERE/../gui}
[ -x "$GUI/run-gui-app.sh" ] || { echo "run-uikit-app: runtime/gui not found at $GUI" >&2; exit 1; }
opts=()
while [ $# -gt 0 ]; do
	case "$1" in
		-d|--display|-s|--screen|-t|--title|-w|--timeout|-l|--log) opts+=("$1" "$2"); shift 2 ;;
		--no-fix) opts+=("$1"); shift ;;
		*) break ;;
	esac
done
APP=${1:?usage: run-uikit-app.sh [options] <App.app | executable> [args...]}; shift
APP=${APP%/}
exe=$APP
if [ -d "$APP" ]; then
	if [ -f "$APP/Info.plist" ]; then          # flat iOS bundle
		name=$(python3 -c 'import plistlib,sys; print(plistlib.load(open(sys.argv[1],"rb"))["CFBundleExecutable"])' "$APP/Info.plist")
		exe=$APP/$name
	elif [ -d "$APP/Contents/MacOS" ]; then    # macOS bundle: run-gui-app.sh resolves it
		exe=$APP
	else
		echo "run-uikit-app: $APP has no Info.plist" >&2; exit 1
	fi
fi
if ! python3 "$HERE/tools/macbox-sim-retag.py" --check "$APP" >/dev/null; then
	base=$(basename "$APP")
	dest=/tmp/macbox-uikit-run/$base
	rm -rf "$dest"; mkdir -p /tmp/macbox-uikit-run
	cp -a "$APP" "$dest"
	python3 "$HERE/tools/macbox-sim-retag.py" "$dest" >&2
	exe=$dest${exe#"$APP"}
	echo "RETAGGED_COPY=$dest"
fi
export DISPLAY=${DISPLAY:-:99}
if ! xdpyinfo >/dev/null 2>&1; then  # same Xvfb settings as run-gui-app.sh (MIT-SHM off)
	setsid Xvfb "$DISPLAY" -screen 0 ${MACBOX_XVFB_SCREEN:-1280x1024}x24 -nolisten tcp -extension MIT-SHM </dev/null >"/tmp/xvfb${DISPLAY#:}.log" 2>&1 &
	for _ in $(seq 1 50); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
fi
"$HERE/tools/focus-new-windows.sh" start || true
exec "$GUI/run-gui-app.sh" "${opts[@]}" "$exe" "$@"
