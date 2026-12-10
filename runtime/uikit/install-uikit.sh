#!/usr/bin/env bash
# install-uikit.sh - install the built UIKit into the Darling prefix.
#
#   install-uikit.sh [--no-ios-path]
#
# Puts $UIKIT_OUT/UIKit.framework at /System/iOSSupport/System/Library/Frameworks/UIKit.framework
# (its install name; the Mac Catalyst location Darling's CMake also uses), and, unless
# --no-ios-path, the re-export stub $UIKIT_OUT/UIKit-ios-path.framework/UIKit at
# /System/Library/Frameworks/UIKit.framework/UIKit, the install name iOS(-simulator) binaries
# reference. Like runtime/gui/darling-fix-corecrypto.sh it writes the prefix's overlay upper layer
# ($DPREFIX, default ~/.darling) while the container is stopped; /usr/libexec/darling is untouched.
# Side effect: `darling shutdown` stops every running Darling process.
set -euo pipefail
OUT=${UIKIT_OUT:-$HOME/uikit-out}; PREFIX=${DPREFIX:-$HOME/.darling}
IOSPATH=1; [ "${1:-}" = --no-ios-path ] && IOSPATH=0
[ -f "$OUT/UIKit.framework/Versions/A/UIKit" ] || { echo "install-uikit: build first" >&2; exit 1; }
timeout 60 darling shutdown </dev/null >/dev/null 2>&1 || true
D=$PREFIX/System/iOSSupport/System/Library/Frameworks
mkdir -p "$D"; rm -rf "$D/UIKit.framework"; cp -a "$OUT/UIKit.framework" "$D/"
S=$PREFIX/System/Library/Frameworks/UIKit.framework
rm -rf "$S"
if [ $IOSPATH = 1 ]; then mkdir -p "$S"; cp "$OUT/UIKit-ios-path.framework/UIKit" "$S/UIKit"; fi
timeout 120 darling shell true </dev/null >/dev/null 2>&1
echo "installed: /System/iOSSupport/System/Library/Frameworks/UIKit.framework ($(sha256sum "$OUT/UIKit.framework/Versions/A/UIKit" | cut -c1-16))$([ $IOSPATH = 1 ] && echo ' + /System/Library/Frameworks/UIKit.framework/UIKit stub')"
