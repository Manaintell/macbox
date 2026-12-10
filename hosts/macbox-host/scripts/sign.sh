#!/bin/sh
# Ad-hoc sign the macbox-host binary with the Virtualization entitlement.
#
#   scripts/sign.sh [path/to/macbox-host]
#
# Default binary: .build/release/macbox-host (relative to the package root).
# Set SIGN_IDENTITY to a Developer ID identity to sign for distribution instead of ad hoc ("-").
# Re-signing changes the code hash: TCC grants (Accessibility / Screen Recording) made for
# an ad-hoc signed binary must be re-granted after every rebuild + re-sign.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN=${1:-"$ROOT/.build/release/macbox-host"}
ENT="$ROOT/macbox-host.entitlements"
IDENTITY=${SIGN_IDENTITY:--}

if [ ! -f "$BIN" ]; then
    echo "sign.sh: binary not found: $BIN (build first: swift build -c release)" >&2
    exit 1
fi

if [ "$IDENTITY" = "-" ]; then
    codesign --force --sign - --entitlements "$ENT" "$BIN"
else
    codesign --force --sign "$IDENTITY" --options runtime --timestamp --entitlements "$ENT" "$BIN"
fi

codesign --verify --strict "$BIN"
echo "signed: $BIN"
codesign -d --entitlements - "$BIN" 2>/dev/null | grep -q "com.apple.security.virtualization" \
    || { echo "sign.sh: virtualization entitlement missing after signing" >&2; exit 1; }
echo "entitlement com.apple.security.virtualization: present"
