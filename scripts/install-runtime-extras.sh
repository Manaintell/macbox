#!/usr/bin/env bash
# install-runtime-extras.sh - build and install the optional Darling runtime pieces at the paths
# `macbox --backend darling` discovers by default (docs/DARLING.md, "Optional runtime pieces"),
# plus the Mac-style desktop (runtime/desktop). Used by docker/Dockerfile (and so the E2B
# templates) and scripts/install-ubuntu.sh. Run as root, after Darling, clang-18/lld-18 and
# runtime/scripts (mac-cc) are installed.
#
#   sudo scripts/install-runtime-extras.sh [options]
#     --repo DIR          macbox checkout (default: this script's ../)
#     --share DIR         share root (default /usr/local/share): <share>/macbox/... and
#                         <share>/macbox-fonts/...
#     --car-extract BIN   install this prebuilt car-extract instead of building it with cargo
#     --no-car-extract    leave car-extract alone (the caller installed it)
#     --libcxxfs-shim F   also install runtime/compat2's std::filesystem shim (libc++.1.dylib built on a
#                         Mac by runtime/compat2/libcxxfs/build-mac.sh; it cannot be built on Linux)
#     --no-desktop        skip runtime/desktop (setup-desktop.sh)
#     --no-fonts          skip the fonts (substitutes, Apple-name map, shim, Inter mapping)
#
# Installs (paths for the default share root):
#   /usr/local/share/macbox/inspector/libmacbox_inspector.dylib    runtime/inspector/build.sh
#   /usr/local/share/macbox/assets/libmacbox_assets.dylib          runtime/assets/shim/build.sh
#   /usr/local/share/macbox/bin/car-extract                        runtime/assets/car-extract (cargo --locked)
#   /usr/local/share/macbox/fidelity/MacboxTheme.backend           runtime/fidelity/build-appkit-theme.sh build
#   /usr/local/share/macbox/compat2/libMacboxCompat2.dylib         runtime/compat2/build.sh (NSURLSession, tables, ...)
#   /usr/local/share/macbox/compat2/include/                       its headers (mac-cc -I... for NSURLSession etc.)
#   /usr/local/share/macbox/compat2/libcxxfs/                      only with --libcxxfs-shim (install.sh env)
#   /usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib        runtime/fonts/shim/build-shim.sh, installed by
#                                                                  runtime/fonts/install-fonts.sh --shim (open fonts,
#                                                                  every download pinned by SHA-256 in fonts.lock)
#   /usr/local/share/macbox-fonts/register-app-fonts.sh            runtime/fonts/register-app-fonts.sh
#   /etc/fonts/conf.d/{20-macbox-apple-font-map,99-macbox-apple-system-font}.conf  (Apple names -> open fonts, Inter)
#   /usr/local/share/macbox/runtime/desktop + /usr/local/share/macbox-desktop     runtime/desktop/setup-desktop.sh
#   /usr/local/bin/macbox-desktop -> start-desktop.sh
#
# On a machine without Darling (arm64) the Mach-O pieces are skipped with a message; car-extract,
# the fonts and the desktop are still installed. No Apple software, fonts or SDK is downloaded.
set -euo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
REPO=$(cd "$HERE/.." && pwd)
SHARE=/usr/local/share
CAR_BIN=""
CXXFS=""
DESKTOP=1
FONTS=1
while [ $# -gt 0 ]; do
  case "$1" in
    --repo) REPO=$(cd "$2" && pwd); shift 2 ;;
    --share) SHARE=$2; shift 2 ;;
    --car-extract) CAR_BIN=$2; shift 2 ;;
    --no-car-extract) CAR_BIN=skip; shift ;;
    --libcxxfs-shim) CXXFS=$2; shift 2 ;;
    --no-desktop) DESKTOP=0; shift ;;
    --no-fonts) FONTS=0; shift ;;
    -h|--help) sed -n '2,37p' "$0"; exit 0 ;;
    *) echo "install-runtime-extras: unknown option $1" >&2; exit 2 ;;
  esac
done
[ "$(id -u)" = 0 ] || { echo "install-runtime-extras: run as root" >&2; exit 1; }
log() { printf '[runtime-extras] %s\n' "$*" >&2; }
MB=$SHARE/macbox
FH=$SHARE/macbox-fonts
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$MB/inspector" "$MB/assets" "$MB/bin" "$MB/fidelity" "$MB/compat2" "$FH/lib"

if [ -d /usr/libexec/darling/System ]; then
  log "inspector"
  bash "$REPO/runtime/inspector/build.sh" "$WORK/inspector" >/dev/null
  install -m 0644 "$WORK/inspector/libmacbox_inspector.dylib" "$MB/inspector/libmacbox_inspector.dylib"

  log "asset-catalog shim"
  bash "$REPO/runtime/assets/shim/build.sh" "$WORK/libmacbox_assets.dylib" >/dev/null
  install -m 0644 "$WORK/libmacbox_assets.dylib" "$MB/assets/libmacbox_assets.dylib"

  log "AppKit theme + fixes bundle"
  bash "$REPO/runtime/fidelity/build-appkit-theme.sh" build "$WORK/theme"
  rm -rf "$MB/fidelity/MacboxTheme.backend"
  cp -R "$WORK/theme/MacboxTheme.backend" "$MB/fidelity/"

  log "compat2 (NSURLSession, view-based tables, Foundation fixes)"
  bash "$REPO/runtime/compat2/build.sh" "$WORK/compat2" >/dev/null
  install -m 0644 "$WORK/compat2/libMacboxCompat2.dylib" "$MB/compat2/libMacboxCompat2.dylib"
  rm -rf "$MB/compat2/include"; cp -R "$REPO/runtime/compat2/include" "$MB/compat2/include"
  if [ -n "$CXXFS" ]; then
    log "libcxxfs std::filesystem shim"
    bash "$REPO/runtime/compat2/libcxxfs/install.sh" env "$CXXFS" "$MB/compat2/libcxxfs" >&2
  fi

  if [ "$FONTS" = 1 ]; then
    log "fonts shim"
    bash "$REPO/runtime/fonts/shim/build-shim.sh" "$WORK/fonts" >/dev/null
  fi
else
  log "no Darling at /usr/libexec/darling ($(uname -m)): skipping inspector, assets shim, theme and fonts shim"
fi

log "car-extract"
if [ "$CAR_BIN" = skip ]; then
  :
elif [ -n "$CAR_BIN" ]; then
  install -m 0755 "$CAR_BIN" "$MB/bin/car-extract"
elif command -v cargo >/dev/null 2>&1; then
  CARGO_TARGET_DIR="$WORK/car-target" cargo build --release --locked --quiet \
    --manifest-path "$REPO/runtime/assets/car-extract/Cargo.toml"
  install -m 0755 "$WORK/car-target/release/car-extract" "$MB/bin/car-extract"
else
  log "warning: no cargo and no --car-extract: asset catalogs will not be extracted at install"
fi

if [ "$FONTS" = 1 ]; then
  log "fonts (open substitutes, Apple-name map, SF Symbols fallback, shim)"
  shim=()
  [ -f "$WORK/fonts/libmacbox-fonts.dylib" ] && shim=(--shim "$WORK/fonts/libmacbox-fonts.dylib")
  bash "$REPO/runtime/fonts/install-fonts.sh" --home "$FH" --cache "$WORK/font-cache" "${shim[@]}" >&2
  install -m 0755 "$REPO/runtime/fonts/register-app-fonts.sh" "$FH/register-app-fonts.sh"
  log "Inter as the Apple system font (runtime/uikit/fonts)"
  bash "$REPO/runtime/uikit/fonts/install-fonts.sh" >&2
fi

if [ "$DESKTOP" = 1 ]; then
  log "Mac-style desktop (runtime/desktop)"
  rm -rf "$MB/runtime/desktop"
  mkdir -p "$MB/runtime"
  cp -R "$REPO/runtime/desktop" "$MB/runtime/desktop"
  rm -rf "$MB/runtime/desktop/screenshots"
  chmod 0755 "$MB/runtime/desktop"/*.sh
  MACBOX_DESKTOP_CACHE="$WORK/desktop-cache" bash "$MB/runtime/desktop/setup-desktop.sh" >&2
  rm -rf /usr/local/share/macbox-desktop/cache
  ln -sf "$MB/runtime/desktop/start-desktop.sh" /usr/local/bin/macbox-desktop
fi

chmod -R a+rX "$MB" "$FH" 2>/dev/null || true
log "installed:"
for f in "$MB/inspector/libmacbox_inspector.dylib" "$MB/assets/libmacbox_assets.dylib" "$MB/bin/car-extract" \
         "$MB/compat2/libMacboxCompat2.dylib" \
         "$MB/fidelity/MacboxTheme.backend/Contents/MacOS/MacboxTheme" "$FH/lib/libmacbox-fonts.dylib" \
         "$FH/register-app-fonts.sh" "$MB/runtime/desktop/start-desktop.sh"; do
  if [ -e "$f" ]; then log "  $f"; else log "  (missing) $f"; fi
done
