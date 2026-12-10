#!/usr/bin/env bash
# install-ubuntu.sh - install the macbox stack on a bare Ubuntu 24.04 (noble) x86_64 machine or VM.
#
#   git clone <macbox repo> && cd macbox
#   sudo scripts/install-ubuntu.sh [options]
#
# Installs the same stack as docker/Dockerfile, without Docker:
#   * apt: clang-18, lld-18, llvm-18, Xvfb, xdotool, ImageMagick, build tools
#   * Darling (pinned upstream release debs, SHA-256 checked) + the pipe-safe `darling` shim and
#     `darling-boot` (templates/e2b-darling/files/) in /usr/local/bin
#   * mac-cc, mac-bundle, the clean-room headers and the GUI helpers under
#     /usr/local/share/macbox/runtime, linked into /usr/local/bin
#   * rcodesign (upstream prebuilt binary, SHA-256 checked)
#   * macbox + macboxd built from this checkout with cargo (rustup is installed for the invoking
#     user if cargo is missing), unless --macbox-bin DIR points at prebuilt binaries
#   * the Darling prefix of the invoking user (~/.darling) with macbox's corecrypto fix
#   * the optional Darling runtime pieces at the paths macbox discovers (inspector, asset-catalog
#     shim + car-extract, AppKit theme, fonts shim + open fonts + Inter mapping,
#     register-app-fonts.sh) and the Mac-style desktop (runtime/desktop), through
#     scripts/install-runtime-extras.sh (same as docker/Dockerfile)
#
# Options:
#   --macbox-bin DIR   install macbox/macboxd from DIR instead of building them
#   --no-macbox        skip macbox entirely
#   --with-xtool       also install xtool (latest AppImage, extracted; unverified) - iOS builds
#   --with-node        also install Node.js 24 (official tarball, SHASUMS256-checked)
#   --no-prefix        do not create the Darling prefix now
#   --no-extras        skip scripts/install-runtime-extras.sh
#   --no-desktop       install the extras without the Mac-style desktop
#   -h, --help
#
# Pins (keep in sync with docker/Dockerfile): Darling v0.1.20260608, rcodesign 0.29.0.
# No Apple software is downloaded. Tested only through docker/Dockerfile (same steps) in E2B;
# this script itself has not been run on a bare machine by the macbox authors.

set -euo pipefail

DARLING_ZIP_URL=https://github.com/darlinghq/darling/releases/download/v0.1.20260608/debs_20260608.zip
DARLING_ZIP_SHA256=27469ef3932da2e91dd7fb34b70e3628a3e54b7af9fb5480051f44af35eca1fd
DARLING_DEB_VERSION=0.1.20260609~noble
APPLE_CODESIGN_VERSION=0.29.0
APPLE_CODESIGN_SHA256=dbe85cedd8ee4217b64e9a0e4c2aef92ab8bcaaa41f20bde99781ff02e600002
NODE_MAJOR=24

die() { printf 'install-ubuntu: error: %s\n' "$*" >&2; exit 1; }
log() { printf '\n==> %s\n' "$*"; }

MACBOX_BIN=""; NO_MACBOX=0; WITH_XTOOL=0; WITH_NODE=0; NO_PREFIX=0; NO_EXTRAS=0; NO_DESKTOP=0
while [ $# -gt 0 ]; do
  case "$1" in
    --macbox-bin) MACBOX_BIN="${2:-}"; shift 2 ;;
    --no-macbox) NO_MACBOX=1; shift ;;
    --with-xtool) WITH_XTOOL=1; shift ;;
    --with-node) WITH_NODE=1; shift ;;
    --no-prefix) NO_PREFIX=1; shift ;;
    --no-extras) NO_EXTRAS=1; shift ;;
    --no-desktop) NO_DESKTOP=1; shift ;;
    -h|--help) sed -n '2,38p' "$0"; exit 0 ;;
    *) die "unknown option $1 (see --help)" ;;
  esac
done

[ "$(id -u)" = 0 ] || die "run with sudo (it installs packages and files under /usr/local)"
[ "$(uname -m)" = x86_64 ] || die "Darling only ships x86_64 packages; this machine is $(uname -m)"
# shellcheck disable=SC1091
. /etc/os-release
[ "${VERSION_CODENAME:-}" = noble ] || die "Ubuntu 24.04 (noble) required; found ${PRETTY_NAME:-unknown}"

REPO="$(cd "$(dirname "$0")/.." && pwd -P)"
for f in runtime/scripts/mac-cc runtime/sdk/include templates/e2b-darling/files/darling Cargo.toml; do
  [ -e "$REPO/$f" ] || die "$REPO/$f missing: run this from a macbox checkout"
done
TARGET_USER="${SUDO_USER:-root}"
TARGET_HOME="$(getent passwd "$TARGET_USER" | cut -d: -f6)"
as_user() { if [ "$TARGET_USER" = root ]; then "$@"; else sudo -u "$TARGET_USER" -H "$@"; fi; }
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

log "apt packages"
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -y -q --no-install-recommends \
  ca-certificates curl git file jq unzip xz-utils build-essential pkg-config libssl-dev procps util-linux \
  python3 clang-18 llvm-18 lld-18 xvfb xauth x11-utils xdotool imagemagick fontconfig
ln -sf /usr/lib/llvm-18/bin/ld64.lld /usr/local/bin/ld64.lld

log "Darling ${DARLING_DEB_VERSION}"
if [ "$(dpkg-query -W -f='${Version}' darling-core 2>/dev/null || true)" = "$DARLING_DEB_VERSION" ]; then
  echo "already installed"
else
  curl -fsSL --retry 3 -o "$WORK/debs.zip" "$DARLING_ZIP_URL"
  echo "$DARLING_ZIP_SHA256  $WORK/debs.zip" | sha256sum -c -
  unzip -q "$WORK/debs.zip" -d "$WORK/debs"
  mapfile -t debs < <(find "$WORK/debs" -name '*.deb' | grep -v -E 'dbgsym|-dev_' | sort)
  [ "${#debs[@]}" -gt 0 ] || die "no .deb files in the Darling zip"
  apt-get install -y -q --no-install-recommends "${debs[@]}"
  [ "$(dpkg-query -W -f='${Version}' darling-core)" = "$DARLING_DEB_VERSION" ] || die "darling-core version mismatch"
fi
install -m 0755 "$REPO/templates/e2b-darling/files/darling" /usr/local/bin/darling
install -m 0755 "$REPO/templates/e2b-darling/files/darling-boot" /usr/local/bin/darling-boot

log "macbox runtime (mac-cc, mac-bundle, headers, GUI helpers)"
dst=/usr/local/share/macbox
mkdir -p "$dst/runtime" "$dst/examples"
rm -rf "$dst/runtime/scripts" "$dst/runtime/sdk" "$dst/runtime/gui"
cp -R "$REPO/runtime/scripts" "$REPO/runtime/sdk" "$REPO/runtime/gui" "$dst/runtime/"
rm -rf "$dst/runtime/gui/screenshots"
cp -R "$REPO/examples/." "$dst/examples/"
chmod -R a+rX "$dst"
chmod 0755 "$dst"/runtime/scripts/* "$dst"/runtime/gui/*.sh
ln -sf "$dst/runtime/scripts/mac-cc" /usr/local/bin/mac-cc
ln -sf "$dst/runtime/scripts/mac-bundle" /usr/local/bin/mac-bundle
ln -sf "$dst/runtime/gui/run-gui-app.sh" /usr/local/bin/macbox-run-gui-app
ln -sf "$dst/runtime/gui/gui-ctl.sh" /usr/local/bin/macbox-gui-ctl
ln -sf "$dst/runtime/gui/darling-fix-corecrypto.sh" /usr/local/bin/darling-fix-corecrypto

log "rcodesign ${APPLE_CODESIGN_VERSION}"
name="apple-codesign-${APPLE_CODESIGN_VERSION}-x86_64-unknown-linux-musl"
curl -fsSL -o "$WORK/rcodesign.tar.gz" \
  "https://github.com/indygreg/apple-platform-rs/releases/download/apple-codesign%2F${APPLE_CODESIGN_VERSION}/${name}.tar.gz"
echo "$APPLE_CODESIGN_SHA256  $WORK/rcodesign.tar.gz" | sha256sum -c -
tar -xzf "$WORK/rcodesign.tar.gz" -C "$WORK"
install -m 0755 "$WORK/$name/rcodesign" /usr/local/bin/rcodesign

if [ "$WITH_NODE" = 1 ]; then
  log "Node.js ${NODE_MAJOR}"
  base="https://nodejs.org/dist/latest-v${NODE_MAJOR}.x"
  curl -fsSL -o "$WORK/SHASUMS256.txt" "$base/SHASUMS256.txt"
  file="$(awk '$2 ~ /^node-v[0-9.]+-linux-x64\.tar\.xz$/ { print $2 }' "$WORK/SHASUMS256.txt")"
  [ -n "$file" ] || die "no linux-x64 tarball in $base/SHASUMS256.txt"
  curl -fsSL -o "$WORK/$file" "$base/$file"
  (cd "$WORK" && grep " ${file}\$" SHASUMS256.txt | sha256sum -c -)
  rm -rf /opt/node && mkdir -p /opt/node
  tar -xJf "$WORK/$file" -C /opt/node --strip-components=1 --no-same-owner
  ln -sf /opt/node/bin/node /opt/node/bin/npm /opt/node/bin/npx /usr/local/bin/
fi

if [ "$WITH_XTOOL" = 1 ]; then
  log "xtool (latest AppImage, unverified)"
  curl -fsSL -o "$WORK/xtool.AppImage" "https://github.com/xtool-org/xtool/releases/latest/download/xtool-x86_64.AppImage"
  chmod +x "$WORK/xtool.AppImage"
  (cd "$WORK" && ./xtool.AppImage --appimage-extract >/dev/null)
  rm -rf /usr/local/xtool && mv "$WORK/squashfs-root" /usr/local/xtool && chmod -R a+rX /usr/local/xtool
  ln -sf /usr/local/xtool/AppRun /usr/local/bin/xtool
  echo "xtool needs Swift >= 6.4 on PATH for iOS builds (swift.org/install); not installed here."
fi

if [ "$NO_MACBOX" = 0 ]; then
  log "macbox"
  if [ -n "$MACBOX_BIN" ]; then
    install -m 0755 "$MACBOX_BIN/macbox" /usr/local/bin/macbox
    [ ! -e "$MACBOX_BIN/macboxd" ] || install -m 0755 "$MACBOX_BIN/macboxd" /usr/local/bin/macboxd
  else
    if ! as_user bash -lc 'command -v cargo' >/dev/null 2>&1 && [ ! -x "$TARGET_HOME/.cargo/bin/cargo" ]; then
      echo "cargo not found for $TARGET_USER: installing rustup (stable, minimal profile)"
      curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs -o "$WORK/rustup.sh"
      chmod a+r "$WORK/rustup.sh"
      as_user sh "$WORK/rustup.sh" -y --profile minimal
    fi
    target="$TARGET_HOME/.cache/macbox-target"
    as_user bash -lc "export PATH=\"\$HOME/.cargo/bin:\$PATH\"; cd '$REPO' && CARGO_TARGET_DIR='$target' cargo build --release --locked --bin macbox --bin macboxd"
    install -m 0755 "$target/release/macbox" /usr/local/bin/macbox
    install -m 0755 "$target/release/macboxd" /usr/local/bin/macboxd
  fi
  macbox --version
fi

if [ "$NO_EXTRAS" = 0 ]; then
  log "Darling runtime extras (inspector, asset catalogs, theme, fonts$([ "$NO_DESKTOP" = 1 ] || echo ', desktop'))"
  car=()
  if as_user bash -lc 'export PATH="$HOME/.cargo/bin:$PATH"; command -v cargo' >/dev/null 2>&1; then
    target="$TARGET_HOME/.cache/macbox-target"
    as_user bash -lc "export PATH=\"\$HOME/.cargo/bin:\$PATH\"; CARGO_TARGET_DIR='$target' cargo build --release --locked --manifest-path '$REPO/runtime/assets/car-extract/Cargo.toml'"
    car=(--car-extract "$target/release/car-extract")
  fi
  extra=()
  [ "$NO_DESKTOP" = 1 ] && extra=(--no-desktop)
  bash "$REPO/scripts/install-runtime-extras.sh" --repo "$REPO" "${car[@]}" "${extra[@]}"
  mkdir -p /opt/macbox && [ -e /opt/macbox/runtime ] || ln -sfn "$dst/runtime" /opt/macbox/runtime
fi

if [ "$NO_PREFIX" = 0 ] && [ "$TARGET_USER" != root ]; then
  log "Darling prefix for $TARGET_USER (~/.darling) + corecrypto fix"
  as_user env HOME="$TARGET_HOME" DARLING_PREINIT=1 "$REPO/docker/darling-preinit.sh" || \
    echo "prefix creation failed; it is retried automatically on the first 'darling shell'"
fi

log "done"
cat <<EOF
Try it (as $TARGET_USER):
  macbox doctor
  mac-cc -fobjc-arc -framework AppKit -framework Foundation -o NotesApp $dst/examples/darling-notes/NotesApp.m
  mac-bundle NotesApp dev.macbox.notes NotesApp.app "macbox Notes"
  macbox --backend darling boot && macbox --backend darling install NotesApp.app
  macbox --backend darling launch dev.macbox.notes && macbox --backend darling screenshot -o s.png
  macbox --backend darling ui-tree && macbox --backend darling set-text 'path:0/0/2' 'Buy milk'
  macbox --backend darling press 'Add note' --role Button
  macbox --backend darling shutdown
(boot also starts the Mac-style desktop on macbox's display; MACBOX_DESKTOP=bare turns it off.)
EOF
