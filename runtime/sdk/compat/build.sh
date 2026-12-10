#!/usr/bin/env bash
# Build the macbox compat static libraries (clean-room ObjC categories that
# supply public API Darling's frameworks lack, on top of what they do have).
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Usage: build.sh                 build (if stale) and print the output directory
#        build.sh --print-lib X   build (if stale) and print the path of
#                                 libmacbox_compat_X.a  (X = foundation | appkit)
#        build.sh --clean         remove the cache
#
# Output: $MACBOX_COMPAT_CACHE/<key>/libmacbox_compat_{foundation,appkit}.a
#   MACBOX_COMPAT_CACHE defaults to ${XDG_CACHE_HOME:-$HOME/.cache}/macbox-compat.
#   <key> hashes the compat sources, every SDK header, this script, the clang
#   version and MACBOX_COMPAT_STRICT, so editing any of them rebuilds. Nothing is
#   written into the source tree.
# MACBOX_COMPAT_STRICT=1 adds -Werror (run_tests.sh sets it). It is off by default
# so that a newer clang's new warnings cannot break every Foundation/AppKit link.
#
# mac-cc calls this on every link that names -framework Foundation, AppKit or
# Cocoa and adds -Wl,-force_load,<lib> (force_load: the archives hold only
# categories, which a plain -l would never pull in).
set -euo pipefail

here="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
SDK="$(cd "$here/.." && pwd)"
MAC_CC="${MACBOX_MAC_CC:-$SDK/../scripts/mac-cc}"
CACHE="${MACBOX_COMPAT_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/macbox-compat}"

die() { echo "macbox compat: error: $*" >&2; exit 2; }

find_ar() {
  local c
  for c in llvm-ar llvm-ar-18 llvm-ar-19 llvm-ar-20 llvm-ar-17; do
    command -v "$c" >/dev/null 2>&1 && { command -v "$c"; return; }
  done
  for c in /usr/lib/llvm-*/bin/llvm-ar; do [[ -x "$c" ]] && { echo "$c"; return; }; done
  die "llvm-ar not found (apt-get install llvm-18)"
}

FOUNDATION_SRCS=(MacboxCompatFoundation.m)
APPKIT_SRCS=(MacboxCompatAppKit.m MacboxCompatLayout.m)

if [[ "${1:-}" == "--clean" ]]; then rm -rf "$CACHE"; exit 0; fi

cc_version="$("$MAC_CC" --version 2>/dev/null | head -1 || true)"
strict="${MACBOX_COMPAT_STRICT:-0}"
key="$( { echo "strict=$strict"; cat "$here/build.sh"; for s in "${FOUNDATION_SRCS[@]}" "${APPKIT_SRCS[@]}"; do cat "$here/$s"; done
          find "$SDK/include" -type f -name '*.h' | LC_ALL=C sort | xargs cat; echo "$cc_version"; } |
        sha256sum | cut -c1-16 )"
out="$CACHE/$key"

if [[ ! -f "$out/libmacbox_compat_foundation.a" || ! -f "$out/libmacbox_compat_appkit.a" ]]; then
  AR="$(find_ar)"
  mkdir -p "$CACHE"
  tmp="$(mktemp -d "$CACHE/.build.XXXXXX")"
  trap 'rm -rf "$tmp"' EXIT
  # The categories deliberately implement methods the SDK headers declare on the
  # primary class (that is the point), so that one warning is off.
  flags=(-O2 -fobjc-arc -Wall -Wno-objc-protocol-method-implementation -fvisibility=hidden)
  [[ "$strict" == 1 ]] && flags+=(-Werror)
  for s in "${FOUNDATION_SRCS[@]}" "${APPKIT_SRCS[@]}"; do
    MACBOX_SDK="$SDK" "$MAC_CC" "${flags[@]}" -c -o "$tmp/${s%.m}.o" "$here/$s" ||
      die "compiling $s failed"
  done
  "$AR" rcs "$tmp/libmacbox_compat_foundation.a" $(for s in "${FOUNDATION_SRCS[@]}"; do echo "$tmp/${s%.m}.o"; done)
  "$AR" rcs "$tmp/libmacbox_compat_appkit.a" $(for s in "${APPKIT_SRCS[@]}"; do echo "$tmp/${s%.m}.o"; done)
  # Publish atomically: concurrent mac-cc runs may race to build the same key.
  if ! mv -T "$tmp" "$out" 2>/dev/null; then
    [[ -f "$out/libmacbox_compat_appkit.a" ]] || die "could not publish $out"
    rm -rf "$tmp"
  fi
  trap - EXIT
fi

case "${1:-}" in
  --print-lib)
    case "${2:-}" in
      foundation|appkit) echo "$out/libmacbox_compat_$2.a" ;;
      *) die "--print-lib takes foundation or appkit" ;;
    esac ;;
  "") echo "$out" ;;
  *) die "unknown argument: $1" ;;
esac
