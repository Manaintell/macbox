#!/usr/bin/env bash
# build-lavapipe.sh [PREFIX] - build Mesa's lavapipe (software Vulkan) at the version
# vphone-ios-runner pins (26.0.8 with LLVM 21) into PREFIX (default /opt/lvp-26.0.8) and write
# PREFIX/lvp_icd.json. Ubuntu 26.04's own Mesa is 26.2.4, which vphone-ios-runner reports
# segfaults QEMU right after the unlock (its docs/05-pitfalls.md). Use with
#   VK_DRIVER_FILES=PREFIX/lvp_icd.json
set -euo pipefail
PREFIX="${1:-/opt/lvp-26.0.8}"
MESA_VER=26.0.8
MESA_SHA256="${MESA_SHA256:-caf1c0061a68e88dfa74967a7e780c0e85d65b6c4e334cd69095a5dc54ad78bc}"   # fetched and verified in E2B 2026-12-11
LLVM=21
SUDO=; [ "$(id -u)" = 0 ] || SUDO=sudo
$SUDO apt-get install -y -qq "llvm-$LLVM-dev" python3-mako python3-yaml python3-packaging glslang-tools \
  libdrm-dev libx11-xcb-dev libxcb-dri3-dev libxcb-present-dev libxcb-shm0-dev libxshmfence-dev \
  libxrandr-dev libwayland-dev wayland-protocols libelf-dev byacc flex bison zlib1g-dev libzstd-dev xz-utils >/dev/null
W=$(mktemp -d); cd "$W"
curl -fsSL -o mesa.tar.xz "https://archive.mesa3d.org/mesa-$MESA_VER.tar.xz"
got=$(sha256sum mesa.tar.xz | cut -d' ' -f1); echo "mesa-$MESA_VER.tar.xz sha256 $got"
[ -z "$MESA_SHA256" ] || [ "$got" = "$MESA_SHA256" ] || { echo "sha256 mismatch (want $MESA_SHA256)" >&2; exit 1; }
tar xf mesa.tar.xz && cd "mesa-$MESA_VER"
PATH="/usr/lib/llvm-$LLVM/bin:$PATH" meson setup build --prefix="$PREFIX" --buildtype=release \
  -Dvulkan-drivers=swrast -Dgallium-drivers=llvmpipe -Dllvm=enabled -Dplatforms=x11,wayland \
  -Dglx=disabled -Degl=disabled -Dgbm=disabled -Dopengl=false -Dgles1=disabled -Dgles2=disabled \
  -Dvideo-codecs= -Dbuild-tests=false >/dev/null
ninja -C build
$SUDO ninja -C build install >/dev/null
icd=$(find "$PREFIX" -name 'lvp_icd*.json' | head -n 1)
$SUDO cp "$icd" "$PREFIX/lvp_icd.json"
cat "$PREFIX/lvp_icd.json"
rm -rf "$W"
