#!/usr/bin/env bash
# install-fonts.sh - (root) install Inter (SIL OFL 1.1, Ubuntu package fonts-inter) and the
# fontconfig rules that make it the stand-in for Apple's system font names. Darling's
# libfontconfig is a thin wrapper (/usr/libexec/darling/usr/lib/native/libfontconfig.dylib) over
# the Linux libfontconfig.so, so the Linux /etc/fonts configuration is what Darling apps use.
#   install-fonts.sh [--remove]
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
CONF=/etc/fonts/conf.d/99-macbox-apple-system-font.conf
if [ "${1:-}" = --remove ]; then rm -f "$CONF"; fc-cache -f >/dev/null; echo "removed $CONF"; exit 0; fi
if ! fc-list | grep -q 'Inter'; then
	apt-get update -qq >/dev/null
	DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends fonts-inter >/dev/null
fi
install -m 0644 "$HERE/99-macbox-apple-system-font.conf" "$CONF"
fc-cache -f >/dev/null
echo "fc-match 'San Francisco' -> $(fc-match 'San Francisco')"
echo "fc-match 'San Francisco:bold' -> $(fc-match 'San Francisco:bold')"
echo "fonts that claim the family San Francisco (expected 0): $(fc-list : family | grep -c 'San Francisco' || true)"
