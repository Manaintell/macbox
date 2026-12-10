#!/usr/bin/env bash
# build-appkit-theme.sh - build and install macbox's macOS-like appearance layer for Darling's
# AppKit (Cocotron fork, darling v0.1.20260608 -> darling-cocotron c8d38d16).
#
#   build-appkit-theme.sh build   [OUT]   compile theme/MacboxTheme.m into OUT/MacboxTheme.backend
#   build-appkit-theme.sh install [OUT]   (root) copy it into Darling's AppKit Backends folder
#                                         and install the Inter font mapping (runtime/uikit/fonts)
#   build-appkit-theme.sh remove          (root) uninstall both
#   build-appkit-theme.sh all     [OUT]   build + install                       (default: all)
#
# How it hooks in: Cocotron's NSDisplay loads every bundle in
#   AppKit.framework/Versions/C/Resources/Backends/*.backend
# and only then picks the highest NSPriority backend that initializes (X11, priority 200).
# MacboxTheme.backend has priority 0 and an -init that returns nil, so it never becomes the
# backend; its constructor replaces drawing methods (title bar, controls, system colours) at
# load time. The shipped AppKit binary, its nibs and X11.backend are untouched. Run-time off
# switch: MACBOX_THEME=off. Appearance: MACBOX_APPEARANCE=dark or AppleInterfaceStyle=Dark.
#
# Toolchain: runtime/scripts/mac-cc (Ubuntu clang-18 + ld64.lld, macbox clean-room headers),
# linked against the installed Darling dylibs. No Apple SDK, code, fonts or images.
#
# Env: DARLING_ROOT (default /usr/libexec/darling)
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
CMD=${1:-all}
OUT=${2:-${TMPDIR:-/tmp}/macbox-theme-out}
DL=${DARLING_ROOT:-/usr/libexec/darling}
BACKENDS="$DL/System/Library/Frameworks/AppKit.framework/Versions/C/Resources/Backends"
B="$OUT/MacboxTheme.backend"
log() { printf '[appkit-theme] %s\n' "$*" >&2; }

build() {
  mkdir -p "$B/Contents/MacOS"
  # MACBOX_NO_COMPAT: the theme must not carry runtime/sdk's compat classes (apps link them)
  MACBOX_NO_COMPAT=1 "$REPO/runtime/scripts/mac-cc" -fobjc-arc -O2 -w -bundle \
    -framework AppKit -framework Foundation \
    -o "$B/Contents/MacOS/MacboxTheme" "$HERE/theme/MacboxTheme.m"
  cat >"$B/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>MacboxTheme</string>
  <key>CFBundleIdentifier</key><string>dev.macbox.appkit-theme</string>
  <key>CFBundleName</key><string>MacboxTheme</string>
  <key>CFBundlePackageType</key><string>BNDL</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>NSPrincipalClass</key><string>MacboxThemeBackend</string>
  <key>NSPriority</key><integer>0</integer>
</dict>
</plist>
EOF
  log "built $B ($(stat -c %s "$B/Contents/MacOS/MacboxTheme" 2>/dev/null || stat -f %z "$B/Contents/MacOS/MacboxTheme") bytes)"
}

install_theme() {
  [ -d "$BACKENDS" ] || { log "no AppKit Backends folder at $BACKENDS"; exit 1; }
  [ -f "$B/Contents/MacOS/MacboxTheme" ] || build
  rm -rf "$BACKENDS/MacboxTheme.backend"
  cp -R "$B" "$BACKENDS/"
  log "installed $BACKENDS/MacboxTheme.backend"
  # The Darling prefix is an overlay over $DL; a running prefix can keep serving the previous
  # file, so tell the caller to restart it (`darling shutdown`, as the prefix's user).
  log "if a Darling prefix is running, run 'darling shutdown' so apps load the new theme"
  # System font -> Inter (owned by runtime/uikit; reused here, not duplicated).
  bash "$REPO/runtime/uikit/fonts/install-fonts.sh"
}

case "$CMD" in
  build) build ;;
  install) install_theme ;;
  all) build; install_theme ;;
  remove)
    rm -rf "$BACKENDS/MacboxTheme.backend"; log "removed theme"
    bash "$REPO/runtime/uikit/fonts/install-fonts.sh" --remove ;;
  *) sed -n '2,25p' "$0"; exit 1 ;;
esac
