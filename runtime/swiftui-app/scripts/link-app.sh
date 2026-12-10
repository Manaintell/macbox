#!/bin/bash
# Link CounterApp.o (compiled in the build sandbox) against the installed Darling HEAD root, two-level namespace,
# no -undefined dynamic_lookup, and wrap it in an .app bundle.
# usage: r-link.sh <dir with CounterApp.o>
set -e
cd "$1"; R=/usr/libexec/darling
ld64.lld -execute -arch x86_64 -platform_version macos 26.0 26.0 -syslibroot $R -o CounterApp CounterApp.o \
  -L $R/usr/lib/swift -L $R/usr/lib -F $R/System/Library/Frameworks -ignore_auto_link \
  -lSystem -lobjc -lswiftCore -lswift_Concurrency -lswift_StringProcessing -lswiftSwiftOnoneSupport -lswiftDarwin \
  -lswiftFoundation -lswiftObjectiveC -lswiftDispatch -lswiftCoreFoundation -lswiftCoreGraphics -lswiftAppKit \
  -lswiftCoreText -lswiftUniformTypeIdentifiers -lswiftXPC -framework Combine -framework Symbols -framework SwiftUI
mkdir -p Counter.app/Contents/MacOS && cp CounterApp Counter.app/Contents/MacOS/
cat > Counter.app/Contents/Info.plist <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key>
<string>CounterApp</string>
<key>CFBundleIdentifier</key>
<string>dev.macbox.counter</string>
<key>CFBundleName</key>
<string>Counter</string>
<key>CFBundlePackageType</key>
<string>APPL</string>
</dict></plist>
P
llvm-objdump-18 --macho --dylibs-used CounterApp
llvm-objdump-18 --macho --lazy-bind CounterApp | grep -E 'ButtonVA2A4Text|lazyContent'
