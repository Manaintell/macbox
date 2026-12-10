#!/bin/bash
# install_uikit.sh <UIKit.framework> - put the framework at its install name,
# /System/iOSSupport/System/Library/Frameworks/UIKit.framework, inside the Darling prefix.
# Like runtime/gui/darling-fix-corecrypto.sh it writes into the prefix's overlay upper layer
# ($HOME/.darling) while the container is stopped; /usr/libexec/darling is not modified.
set -eu
SRC=$1; PREFIX=${DPREFIX:-$HOME/.darling}
DEST=$PREFIX/System/iOSSupport/System/Library/Frameworks
timeout 60 darling shutdown </dev/null >/dev/null 2>&1 || true
mkdir -p "$DEST"; rm -rf "$DEST/UIKit.framework"; cp -a "$SRC" "$DEST/"
timeout 120 darling shell true </dev/null >/dev/null 2>&1
darling shell ls -la /System/iOSSupport/System/Library/Frameworks/UIKit.framework/Versions/A/ </dev/null 2>&1
