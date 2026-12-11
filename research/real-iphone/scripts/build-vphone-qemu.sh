#!/usr/bin/env bash
# build-vphone-qemu.sh - build vphone-linux's QEMU fork (machine vresearch101) plus reims-vgpu
# at pinned, verified commits. No Apple files are fetched or needed.
#
#   build-vphone-qemu.sh [DIR]          (default DIR=/opt/vphone-linux; must be writable)
#
# Build at the final path: cargo and meson record absolute paths, so a built tree cannot move.
# Needs the packages in deps-ubuntu.txt and network access to github.com, static.rust-lang.org
# and crates.io. Does NOT run vphone-linux's setup/setup.sh (that refuses root, installs Swift,
# kernel headers and linux-apfs-rw, which only VM creation needs).
#
# Optional: VSOCK_UDS=1 also merges qemu-vphone's vsock-uds branch (virtio-vsock-uds-pci,
# needed where /dev/vhost-vsock does not exist, e.g. E2B) at VSOCK_UDS_SHA.
set -euo pipefail
DIR="${1:-/opt/vphone-linux}"
VPHONE_REPO=https://github.com/YahiaAngelo/vphone-linux.git
VPHONE_REF=5c4e0ec33c0189ee10d484d965848b3b9d37e39f      # v0.6
# The gitlinks recorded by VPHONE_REF (git submodule status); verified after checkout.
QEMU_SHA=be35519d2e04bef43d378d251748f8ae108775f5        # qemu-vphone, branch vphone-kvm
REIMS_SHA=3b74486dd6dd876625ac8985e7bb866b682f223a       # reims-vgpu, branch vphone-kvm-up
M2V_SHA=6adfad109541dcfe2a103569eabdfb34bc7c4cf0         # metal2vulkan, branch vphone-kvm-up2
VSOCK_UDS="${VSOCK_UDS:-0}"
VSOCK_UDS_SHA="${VSOCK_UDS_SHA:-}"

t0=$(date +%s)
stamp() { echo "== [$(( $(date +%s) - t0 ))s] $*"; }

if [ ! -d "$DIR/.git" ]; then
  git init -q "$DIR"
  git -C "$DIR" remote add origin "$VPHONE_REPO"
fi
git -C "$DIR" fetch -q --depth 1 origin "$VPHONE_REF"
git -C "$DIR" checkout -q FETCH_HEAD
[ "$(git -C "$DIR" rev-parse HEAD)" = "$VPHONE_REF" ] || { echo "vphone-linux is not at $VPHONE_REF" >&2; exit 1; }
stamp "vphone-linux $VPHONE_REF"

cd "$DIR"
git submodule update --init qemu reims-vgpu metal2vulkan
check() { local got; got=$(git -C "$1" rev-parse HEAD); [ "$got" = "$2" ] || { echo "$1 is at $got, expected $2" >&2; exit 1; }; }
check qemu "$QEMU_SHA"; check reims-vgpu "$REIMS_SHA"; check metal2vulkan "$M2V_SHA"
stamp "submodules verified"

if [ "$VSOCK_UDS" = 1 ]; then
  [ -n "$VSOCK_UDS_SHA" ] || { echo "VSOCK_UDS=1 needs VSOCK_UDS_SHA" >&2; exit 1; }
  git -C qemu fetch -q origin "$VSOCK_UDS_SHA"
  git -C qemu -c user.email=build@localhost -c user.name=build merge --no-edit -q "$VSOCK_UDS_SHA"
  stamp "merged vsock-uds $VSOCK_UDS_SHA into qemu -> $(git -C qemu rev-parse HEAD)"
fi

# rustup: reims-vgpu pins its toolchain in rust-toolchain.toml.
if ! command -v cargo >/dev/null 2>&1; then
  [ -r "$HOME/.cargo/env" ] || curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
  # shellcheck disable=SC1091
  . "$HOME/.cargo/env"
fi
stamp "rust $(rustc --version)"

./build.sh
# qemu-img from the same tree (Disk.qcow2 overlays).
ninja -C qemu/build qemu-img
stamp "build.sh done"

Q=qemu/build/qemu-system-aarch64
"$Q" --version | head -1
"$Q" -machine help | grep -E '^vresearch101' || { echo "no vresearch101 machine" >&2; exit 1; }
if "$Q" -device help 2>/dev/null | grep -q '"virtio-vsock-uds-pci"'; then echo "vsock: uds device present"; else echo "vsock: NO virtio-vsock-uds-pci (needs /dev/vhost-vsock)"; fi
sha256sum "$Q" qemu/build/qemu-img
stamp "done"
