#!/bin/bash
# install-reexport-shim.sh - install a shim from build-reexport-shim.sh into the Darling prefix.
#
# In the prefix's overlay upper layer ($DPREFIX or ~/.darling) it places the renamed copy of Darling's framework
# (LC_ID_DYLIB patched in place) and the shim at the framework's path. /usr/libexec/darling is not modified;
# "uninstall" removes both files. Runs `darling shutdown` (files can only be added while the overlay is unmounted).
# usage: install-reexport-shim.sh <shim file> <framework install name> <renamed install name>
#        install-reexport-shim.sh uninstall <framework install name> <renamed install name>
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
PREFIX=${DPREFIX:-$HOME/.darling}; ROOT=${DARLING_ROOT:-/usr/libexec/darling}
SHIM=$1 FW=$2 REN=$3
stop() { timeout 60 darling shutdown </dev/null >/dev/null 2>&1 || true; }
boot() { timeout 180 darling shell true </dev/null >/dev/null 2>&1; }
if [ "$SHIM" = uninstall ]; then stop; rm -f "$PREFIX$FW" "$PREFIX$REN"; boot; echo uninstalled; exit 0; fi
[ -d "$PREFIX" ] || boot
test -s "$SHIM" || { echo "no shim at $SHIM" >&2; exit 1; }
[ -e "$PREFIX$REN" ] && [ -e "$PREFIX$FW" ] && { echo "already installed: $PREFIX$REN" >&2; exit 1; }
stop
mkdir -p "$(dirname "$PREFIX$FW")"
python3 "$HERE/rename-install-name.py" "$ROOT$FW" "$PREFIX$REN" "$FW" "$REN"
install -m 755 "$SHIM" "$PREFIX$FW"
boot
timeout 60 darling shell /bin/sh -c 'sw_vers -productVersion' </dev/null || { echo "Darling no longer starts; run: $0 uninstall $FW $REN" >&2; exit 1; }
echo "installed $PREFIX$FW (re-exports $REN)"
