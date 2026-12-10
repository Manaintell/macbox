#!/bin/sh
# How the OpenSwiftUI symbol set in data/ was produced (run inside an E2B sandbox built from the
# swift.org image `swift:6.3-noble`, 8 vCPU / 8 GB; template alias macbox-swift63).
# Darling's fork (darlinghq/OpenSwiftUI@275d02c1) does not build on Linux (Darwin-only imports:
# objc/runtime.h, Symbols, CoreGraphics, CGPath API), so its upstream base commit is built instead.
set -e
mkdir -p /w/up && cd /w/up && git init -q && git remote add origin https://github.com/OpenSwiftUIProject/OpenSwiftUI.git
git fetch -q --depth 1 origin 0f791a97a64ac82ded659fd5475876a25e2d6001 && git checkout -q FETCH_HEAD
# The package reads its switches with the OPENSWIFTUI_ prefix; LIBRARY_EVOLUTION=1 alone is ignored.
export OPENSWIFTUI_LIBRARY_EVOLUTION=1
swift build -c debug --product OpenSwiftUI -j 8
cd .build/x86_64-unknown-linux-gnu/debug
# Exported names: GLOBAL symbols with DEFAULT or PROTECTED visibility, defined in the objects of the two targets.
for t in OpenSwiftUI OpenSwiftUICore; do
  find $t.build -name '*.o' | xargs -n 50 readelf -sW | \
    awk '$5=="GLOBAL" && ($6=="DEFAULT"||$6=="PROTECTED") && $7!="UND" {print $8}' | sort -u > /w/$t.public.syms
done
# Then, on the Mac: swift-demangle --compact < syms > dem; scripts/compare.py; scripts/report.py
