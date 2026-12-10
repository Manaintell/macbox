#!/bin/bash
# Compile the counter app for x86_64-apple-macos against the SwiftUI module of the Darling build tree
# (build sandbox, after build-darling-head.sh). usage: build-app.sh <CounterApp.swift>
set -x
SRC=$(realpath "${1:-CounterApp.swift}")
B=/w/build; D=/w/darling
SDK=$D/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk
STDLIB=$D/src/external/swift/stdlib-modules
MODS=$B/swift-overlay-modules/x86_64
RES=$B/swift-resource
mkdir -p /w/app && cd /w/app
t0=$(date +%s%N)
swiftc -c -parse-as-library -module-name CounterApp -target x86_64-apple-macosx26.0 -sdk $SDK -resource-dir $RES \
  -I $STDLIB -I $MODS -module-cache-path /w/app/cache \
  -Xcc -iframework -Xcc $SDK/System/Library/Frameworks/CoreServices.framework/Frameworks -swift-version 5 \
  @$B/src/external/swift/openswiftui-test-flags.rsp -Onone -o CounterApp.o "$SRC"
echo SWIFTC_RC=$? $(( ($(date +%s%N)-t0)/1000000 ))ms
llvm-nm-18 -u CounterApp.o | grep -a 's7SwiftUI' | sed 's/^ *U *//' | sort > swiftui-imports.txt; wc -l swiftui-imports.txt
llvm-nm-18 -u CounterApp.o | grep -av 's7SwiftUI' | sort > other-imports.txt; wc -l other-imports.txt
llvm-objdump-18 --macho --private-headers CounterApp.o | grep -A3 LC_LINKER_OPTION | grep string | sort -u
