#!/bin/bash
# Build Darling HEAD (x86_64 only) with SwiftUI.framework, in an E2B sandbox from template macbox-swift63
# (swift:6.3-noble, Swift 6.3.3, 8 vCPU / 8 GB, 25 GB disk), and pack a DESTDIR install as /w/out/darling-head.tgz.
# Consolidated from the steps that were run one by one (README "What was run"); the run hit and fixed the failures
# noted inline. usage: build-darling-head.sh <dir with the two patches of ../patches>
set -ex
PATCHES=$(realpath "$1")
export DEBIAN_FRONTEND=noninteractive
sudo apt-get update -qq
sudo -E apt-get install -y -qq cmake ninja-build git-lfs clang-18 lld-18 llvm-18 llvm-18-dev bison flex pkg-config file xz-utils \
  libfuse-dev libudev-dev libcap2-bin libcap-dev libcairo2-dev libgl1-mesa-dev libglu1-mesa-dev libtiff5-dev libfreetype6-dev \
  libelf-dev libxml2-dev libegl1-mesa-dev libgles-dev libfontconfig1-dev libbsd-dev libx11-dev libxext-dev libxi-dev libxrandr-dev \
  libxcursor-dev libxfixes-dev libxcomposite-dev libxdamage-dev libxkbcommon-dev libxkbfile-dev libwayland-dev wayland-protocols \
  libgif-dev libavutil-dev libpulse-dev libavformat-dev libavcodec-dev libswresample-dev libswscale-dev libdbus-1-dev libssl-dev \
  libvulkan-dev libpipewire-0.3-dev gcc-multilib libc6-dev-i386 python3
# (xz-utils: icu's CMakeLists needs xz; libxi-dev: the X11 checks; libswscale-dev: CoreAudio's wrapgen dlopens libswscale.so)
sudo mkdir -p /w && sudo chown "$USER" /w && cd /w
git clone -q --filter=blob:none --no-checkout https://github.com/darlinghq/darling.git darling
cd darling && git checkout -q 0f49f030b4db8edf0c57275bd3dbe6742f5699bb
git submodule update --init --depth 1 --jobs 16                      # 97 s, 6.0 GB
# nested submodules (openpam's pam_modules, metal's mslc/indium, OpenAttributeGraph's swift-runtime-headers, ...)
for d in $(git config -f .gitmodules --get-regexp 'path$' | awk '{print $2}'); do
  [ -f "$d/.gitmodules" ] && (cd "$d" && git submodule update --init --recursive --depth 1 --jobs 8)
done
# the swift.org 6.3.3 macOS runtime dylibs are Git LFS objects of darling-swift
(cd src/external/swift && git lfs install --local && git lfs pull --include='*.dylib')
# the two local patches
(cd src/external/OpenAttributeGraph && git apply "$PATCHES/OpenAttributeGraph-0001-counted-by-darling-sdk.patch")
(cd src/external/OpenSwiftUI && git apply "$PATCHES/OpenSwiftUI-0001-milestone-Button-WindowGroup.patch")
cmake -S /w/darling -B /w/build -G Ninja -DCMAKE_C_COMPILER=clang-18 -DCMAKE_CXX_COMPILER=clang++-18 \
  -DDARLING_ARCHS=x86_64 -DSWIFT_TOOLCHAIN=/usr -DSWIFT_TOOLCHAIN_REQUIRED=ON -DDARLING_BUILD_OPENSWIFTUI=ON \
  -DCMAKE_INSTALL_PREFIX=/usr -DCMAKE_BUILD_TYPE=Release
cd /w/build
ninja -j8 openswiftui        # SwiftUI.framework and what it links (6,801 steps)
ninja -j8                    # the rest of Darling (stock components), needed to run it: see README
DESTDIR=/w/inst ninja install
mkdir -p /w/out && tar czf /w/out/darling-head.tgz -C /w/inst .
