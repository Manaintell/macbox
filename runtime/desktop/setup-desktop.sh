#!/usr/bin/env bash
# setup-desktop.sh - install the macbox "Mac-style" desktop on Ubuntu 24.04 (run once, e.g. in a
# template build). Idempotent. Needs root (uses sudo when not root) and network for apt + 2 files.
#
#   runtime/desktop/setup-desktop.sh [--no-apt] [--prefix /usr/local/share/macbox-desktop]
#
# Installs (apt, Ubuntu noble): xfwm4 (window manager, its compositor off), picom (compositor:
# shadows + rounded corners), hsetroot (wallpaper), dbus-x11 (xfconf needs a session bus),
# python3-gi + GTK 3 + python3-xlib (menu bar, dock, Simulator), fonts-inter if Inter is missing.
# Downloads (pinned by SHA-256 in assets.lock): the WhiteSur GTK/xfwm4 theme (MIT) and a public
# domain wallpaper. Nothing from Apple is downloaded. Set MACBOX_DESKTOP_CACHE to a directory that
# already holds the files (named by their sha256) to install offline.
# Env: MACBOX_TITLEBAR_COLOR (default e5e5e5: the WhiteSur title bar is recoloured to Darling's
#      in-window menu strip so the two read as one toolbar; "none" keeps WhiteSur's white).
set -euo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
PREFIX=/usr/local/share/macbox-desktop
APT=1
while [ $# -gt 0 ]; do
	case "$1" in
		--no-apt) APT=0; shift ;;
		--prefix) PREFIX=$2; shift 2 ;;
		-h|--help) sed -n '2,17p' "$0"; exit 0 ;;
		*) echo "setup-desktop: unknown option $1" >&2; exit 1 ;;
	esac
done
SUDO=; [ "$(id -u)" = 0 ] || SUDO=sudo
log() { echo "setup-desktop: $*" >&2; }
t0=$(date +%s)

# ---- packages --------------------------------------------------------------------------
PKGS="xvfb x11-utils xdotool imagemagick xz-utils curl xfwm4 picom hsetroot dbus-x11 python3-gi python3-gi-cairo
      gir1.2-gtk-3.0 python3-xlib librsvg2-common"
if [ "$APT" = 1 ]; then
	missing=$(for p in $PKGS; do dpkg-query -W -f='${Status}\n' "$p" 2>/dev/null | grep -q 'install ok installed' || echo "$p"; done)
	fc-list 2>/dev/null | grep -qi '/inter' || fc-list : family 2>/dev/null | grep -qx 'Inter' || missing="$missing fonts-inter"
	if [ -n "$(echo $missing)" ]; then
		log "apt install:" $missing
		$SUDO apt-get update -qq
		$SUDO env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends $missing >/dev/null
		$SUDO rm -rf /var/lib/apt/lists/*
	fi
fi

# ---- pinned downloads -------------------------------------------------------------------
CACHE=${MACBOX_DESKTOP_CACHE:-$PREFIX/cache}
$SUDO mkdir -p "$CACHE" "$PREFIX"
fetch() {   # name -> path of the verified file
	local name=$1 sha url f
	read -r sha url < <(awk -v n="$name" '$1==n {print $2, $3}' "$HERE/assets.lock")
	f=$CACHE/$sha
	if [ ! -f "$f" ] || [ "$(sha256sum "$f" | cut -d' ' -f1)" != "$sha" ]; then
		log "download $name"
		local tmp; tmp=$(mktemp)
		curl -fsSL --retry 3 -A 'macbox-desktop-setup/1.0' -o "$tmp" "$url"
		local got; got=$(sha256sum "$tmp" | cut -d' ' -f1)
		[ "$got" = "$sha" ] || { log "SHA-256 mismatch for $name: got $got want $sha"; rm -f "$tmp"; exit 1; }
		$SUDO install -m 0644 "$tmp" "$f"; rm -f "$tmp"
	fi
	echo "$f"
}
theme_tgz=$(fetch whitesur-gtk)
wall_src=$(fetch wallpaper)

# ---- theme: WhiteSur-Light (gtk-3.0 + xfwm4 only) ---------------------------------------
THEME=/usr/share/themes/WhiteSur-Light
if [ ! -f "$THEME/.macbox-$(basename "$theme_tgz")" ]; then
	tmp=$(mktemp -d)
	tar -xzf "$theme_tgz" -C "$tmp" --wildcards '*/release/WhiteSur-Light.tar.xz' '*/COPYING'
	top=$(ls -d "$tmp"/WhiteSur-gtk-theme-*)
	tar -xJf "$top/release/WhiteSur-Light.tar.xz" -C "$tmp" WhiteSur-Light/gtk-3.0 WhiteSur-Light/xfwm4 WhiteSur-Light/index.theme
	$SUDO rm -rf "$THEME"
	$SUDO mkdir -p "$THEME"
	$SUDO cp -r "$tmp/WhiteSur-Light/gtk-3.0" "$tmp/WhiteSur-Light/xfwm4" "$tmp/WhiteSur-Light/index.theme" "$THEME/"
	$SUDO cp "$top/COPYING" "$THEME/COPYING"
	printf 'WhiteSur-Light from https://github.com/vinceliuice/WhiteSur-gtk-theme (MIT, see COPYING)\npinned tarball sha256 %s\n' \
		"$(basename "$theme_tgz")" | $SUDO tee "$THEME/SOURCE.macbox" >/dev/null
	color=${MACBOX_TITLEBAR_COLOR:-e5e5e5}
	if [ "$color" != none ]; then
		$SUDO python3 "$HERE/lib/mbtool.py" recolor-titlebar "$THEME/xfwm4" "$color" >&2
		$SUDO sed -i 's/^active_text_color=.*/active_text_color=#3d3d3d/; s/^inactive_text_color=.*/inactive_text_color=#9a9a9a/' "$THEME/xfwm4/themerc"
	fi
	$SUDO touch "$THEME/.macbox-$(basename "$theme_tgz")"
	rm -rf "$tmp"
fi

# ---- settings: xfwm4 (xfconf system default), GTK ---------------------------------------
$SUDO install -D -m 0644 "$HERE/config/xfwm4.xml" /etc/xdg/xfce4/xfconf/xfce-perchannel-xml/xfwm4.xml
$SUDO install -D -m 0644 "$HERE/config/gtk-settings.ini" /etc/gtk-3.0/settings.ini

# ---- wallpaper (pre-scaled for the default screen so start-up does no image work) --------
$SUDO install -m 0644 "$wall_src" "$PREFIX/wallpaper.jpg"
SIZE=${MACBOX_SCREEN:-1512x982}
if [ ! -f "$PREFIX/wallpaper-$SIZE.png" ]; then
	$SUDO python3 "$HERE/lib/mbtool.py" wallpaper "$PREFIX/wallpaper.jpg" "${SIZE%x*}" "${SIZE#*x}" "$PREFIX/wallpaper-$SIZE.png"
fi
# warm the Python bytecode caches of the shell and Simulator (faster first start)
$SUDO python3 -m compileall -q "$HERE/lib" >/dev/null 2>&1 || true

log "done in $(( $(date +%s) - t0 )) s; start it with $HERE/start-desktop.sh"
