#!/usr/bin/env bash
# extract-sdk.sh - turn a user-supplied Xcode.xip (or Xcode.app) into the SDKs macbox builds with.
#
# macbox never downloads Xcode. Download Xcode yourself from
# https://developer.apple.com/download/all/?q=Xcode (Apple ID + license acceptance required;
# xtool recommends Xcode 27.1) and pass the path here.
#
#   iOS (and SwiftPM macOS) builds use xtool's "darwin" Swift SDK:
#     xtool sdk install <Xcode.xip|Xcode.app> [--slim]   installs into
#         $XDG_CONFIG_HOME/swiftpm/swift-sdks/darwin.artifactbundle, or
#         ~/.swiftpm/swift-sdks/darwin.artifactbundle when XDG_CONFIG_HOME is unset
#     xtool sdk build <Xcode.xip|Xcode.app> <outDir>     writes <outDir>/darwin.xtoolsdk (slim,
#         reusable: install it elsewhere with `xtool sdk install <outDir>/darwin.xtoolsdk`)
#     (xtool Sources/XToolSupport/SDKCommand.swift; docs/research/xtool.md)
#
#   Rust/C macOS builds use osxcross, whose SDK tarball is produced on Linux by
#     tools/gen_sdk_package_pbzx.sh <Xcode.xip>   -> MacOSX<ver>.sdk.tar.xz in the osxcross root
#   (osxcross docs/building/sdk.md:38-44; docs/research/osxcross.md). It needs up to 45 GB of
#   free disk, network access to github.com (it clones and builds xar and pbzx), and refuses to
#   run on macOS.
#
# The outputs contain Apple software. Keep them private; never commit or publish them.

set -euo pipefail

PROG="$(basename "$0")"

usage() {
  cat <<EOF
Usage: $PROG [mode...] [options] <Xcode.xip | Xcode.app>

Modes (default: --xtool-install):
  --xtool-install          Run 'xtool sdk install <input>' (installs the darwin Swift SDK for
                           the current user).
  --slim                   With --xtool-install: pass --slim (smaller SDK, cannot be rebuilt
                           in place on update).
  --xtool-build DIR        Run 'xtool sdk build <input> DIR': writes DIR/darwin.xtoolsdk, a slim
                           SDK you can cache and later install with
                           'xtool sdk install DIR/darwin.xtoolsdk'.
  --install-built          With --xtool-build: also install DIR/darwin.xtoolsdk afterwards.
  --osxcross DIR           Package the MacOSX SDK with osxcross and move the resulting
                           MacOSX<ver>.sdk.tar.xz into DIR (Linux only).

Options:
  --osxcross-src PATH      osxcross checkout (default: \$OSXCROSS_SRC, else /opt/osxcross-src).
  --skip-space-check       Do not abort when free disk space looks too small.
  -h, --help               Show this help.

Examples:
  $PROG ~/Downloads/Xcode_27.1.xip
  $PROG --xtool-build /srv/sdk --install-built ~/Downloads/Xcode_27.1.xip
  $PROG --xtool-install --osxcross /srv/sdk ~/Downloads/Xcode_27.1.xip

To bake the osxcross toolchain into a PRIVATE image afterwards:
  docker buildx build -f docker/Dockerfile --build-context sdk=/srv/sdk -t <private-registry>/macbox .
  (A macOS SDK 27+ needs ld64.lld >= 23.1.3; the image's default LLVM_VERSION=18 is older, so
  that build stops with an error. Use an SDK from Xcode 26 or older for osxcross, or pass a
  newer --build-arg LLVM_VERSION. See docker/README.md.)
EOF
}

die() { printf '%s: error: %s\n' "$PROG" "$*" >&2; exit 1; }
info() { printf '==> %s\n' "$*"; }
warn() { printf '%s: warning: %s\n' "$PROG" "$*" >&2; }

# Absolute, symlink-resolved path of an existing file or directory (portable; no realpath -e).
abspath() {
  local p="$1"
  if [ -d "$p" ]; then
    (cd "$p" && pwd -P)
  else
    local dir base
    dir="$(dirname "$p")"
    base="$(basename "$p")"
    printf '%s/%s\n' "$(cd "$dir" && pwd -P)" "$base"
  fi
}

# Free space in GiB on the filesystem holding $1 (POSIX df -Pk: column 4 = available KiB).
free_gib() {
  df -Pk "$1" 2>/dev/null | awk 'NR==2 { printf "%d\n", $4 / 1048576 }'
}

check_space() {
  local dir="$1" need="$2" what="$3" have
  have="$(free_gib "$dir")"
  if [ -z "$have" ]; then
    warn "could not determine free space in $dir"
    return 0
  fi
  if [ "$have" -lt "$need" ]; then
    if [ "$SKIP_SPACE_CHECK" = 1 ]; then
      warn "$what: only ${have} GiB free in $dir (recommended: ${need} GiB); continuing (--skip-space-check)"
    else
      die "$what: only ${have} GiB free in $dir; ${need} GiB recommended. Free space or pass --skip-space-check."
    fi
  fi
}

# --- argument parsing --------------------------------------------------------------------------
DO_XTOOL_INSTALL=0
SLIM=0
XTOOL_BUILD_DIR=""
INSTALL_BUILT=0
OSXCROSS_OUT=""
OSXCROSS_SRC_DIR="${OSXCROSS_SRC:-/opt/osxcross-src}"
SKIP_SPACE_CHECK=0
INPUT=""

need_arg() { [ "$#" -ge 2 ] && [ -n "$2" ] || die "$1 requires an argument"; }

while [ "$#" -gt 0 ]; do
  case "$1" in
    --xtool-install) DO_XTOOL_INSTALL=1 ;;
    --slim) SLIM=1 ;;
    --xtool-build) need_arg "$@"; XTOOL_BUILD_DIR="$2"; shift ;;
    --install-built) INSTALL_BUILT=1 ;;
    --osxcross) need_arg "$@"; OSXCROSS_OUT="$2"; shift ;;
    --osxcross-src) need_arg "$@"; OSXCROSS_SRC_DIR="$2"; shift ;;
    --skip-space-check) SKIP_SPACE_CHECK=1 ;;
    -h|--help) usage; exit 0 ;;
    --) shift; break ;;
    -*) die "unknown option: $1 (see --help)" ;;
    *)
      [ -z "$INPUT" ] || die "only one input path is accepted (got '$INPUT' and '$1')"
      INPUT="$1"
      ;;
  esac
  shift
done
if [ "$#" -gt 0 ]; then
  [ -z "$INPUT" ] && [ "$#" -eq 1 ] || die "only one input path is accepted"
  INPUT="$1"
fi

[ -n "$INPUT" ] || { usage >&2; exit 2; }

if [ "$DO_XTOOL_INSTALL" = 0 ] && [ -z "$XTOOL_BUILD_DIR" ] && [ -z "$OSXCROSS_OUT" ]; then
  DO_XTOOL_INSTALL=1
fi
if [ "$SLIM" = 1 ] && [ "$DO_XTOOL_INSTALL" = 0 ]; then
  die "--slim only applies to --xtool-install"
fi
if [ "$INSTALL_BUILT" = 1 ] && [ -z "$XTOOL_BUILD_DIR" ]; then
  die "--install-built requires --xtool-build DIR"
fi
if [ "$INSTALL_BUILT" = 1 ] && [ "$DO_XTOOL_INSTALL" = 1 ]; then
  die "--install-built and --xtool-install both install an SDK; pick one"
fi

# --- input validation --------------------------------------------------------------------------
# Same rules as xtool's SDKBuilder.Input (Sources/XToolSupport/SDKBuilder.swift:16-50): a file must
# start with the 4-byte xar magic "xar!", a directory must contain Contents/Developer.
[ -e "$INPUT" ] || die "input not found: $INPUT"
INPUT="$(abspath "$INPUT")"
INPUT_KIND=""
if [ -d "$INPUT" ]; then
  [ -d "$INPUT/Contents/Developer" ] \
    || die "$INPUT is a directory but has no Contents/Developer; pass Xcode.app (or Xcode.xip)"
  INPUT_KIND=app
elif [ -f "$INPUT" ]; then
  [ -r "$INPUT" ] || die "cannot read $INPUT"
  magic="$(head -c 4 "$INPUT" 2>/dev/null || true)"
  [ "$magic" = "xar!" ] \
    || die "$INPUT does not start with the xar magic 'xar!'; is it really an Xcode .xip? (a partial download or an HTML error page fails this check)"
  INPUT_KIND=xip
else
  die "$INPUT is neither a regular file nor a directory"
fi
info "Input: $INPUT ($INPUT_KIND)"

# --- xtool -------------------------------------------------------------------------------------
# stdin is /dev/null so that xtool fails instead of blocking on an interactive prompt.
run_xtool() {
  command -v xtool >/dev/null 2>&1 \
    || die "xtool not found on PATH. Install it (docker/Dockerfile does) from https://github.com/xtool-org/xtool/releases"
  command -v swift >/dev/null 2>&1 \
    || warn "swift is not on PATH; xtool needs a Swift 6.4 toolchain to build apps"
  info "xtool $*"
  xtool "$@" </dev/null
}

if [ -n "$XTOOL_BUILD_DIR" ]; then
  mkdir -p "$XTOOL_BUILD_DIR"
  XTOOL_BUILD_DIR="$(abspath "$XTOOL_BUILD_DIR")"
  [ ! -e "$XTOOL_BUILD_DIR/darwin.xtoolsdk" ] \
    || die "$XTOOL_BUILD_DIR/darwin.xtoolsdk already exists; remove it or choose another directory"
  run_xtool sdk build "$INPUT" "$XTOOL_BUILD_DIR"
  [ -e "$XTOOL_BUILD_DIR/darwin.xtoolsdk" ] \
    || die "xtool reported success but $XTOOL_BUILD_DIR/darwin.xtoolsdk is missing"
  info "Built reusable SDK: $XTOOL_BUILD_DIR/darwin.xtoolsdk"
  if [ "$INSTALL_BUILT" = 1 ]; then
    run_xtool sdk install "$XTOOL_BUILD_DIR/darwin.xtoolsdk"
  fi
fi

if [ "$DO_XTOOL_INSTALL" = 1 ]; then
  if [ "$SLIM" = 1 ]; then
    run_xtool sdk install "$INPUT" --slim
  else
    run_xtool sdk install "$INPUT"
  fi
fi

if [ "$DO_XTOOL_INSTALL" = 1 ] || [ "$INSTALL_BUILT" = 1 ]; then
  status="$(xtool sdk status </dev/null 2>&1 || true)"
  printf '%s\n' "$status"
  case "$status" in
    *"Darwin SDK is installed"*) info "xtool darwin SDK installed." ;;
    *) die "xtool sdk status does not report an installed SDK" ;;
  esac
fi

# --- osxcross ----------------------------------------------------------------------------------
if [ -n "$OSXCROSS_OUT" ]; then
  [ "$(uname -s)" != Darwin ] \
    || die "osxcross SDK packaging runs on Linux only (gen_sdk_package_pbzx.sh refuses Darwin)"
  [ -f "$OSXCROSS_SRC_DIR/tools/gen_sdk_package_pbzx.sh" ] \
    || die "no osxcross checkout at $OSXCROSS_SRC_DIR (pass --osxcross-src or set OSXCROSS_SRC)"
  [ -w "$OSXCROSS_SRC_DIR" ] \
    || die "$OSXCROSS_SRC_DIR is not writable (osxcross builds xar/pbzx and writes the tarball there)"
  for tool in clang make cpio git patch xz; do
    command -v "$tool" >/dev/null 2>&1 || die "osxcross packaging needs '$tool' on PATH"
  done
  mkdir -p "$OSXCROSS_OUT"
  OSXCROSS_OUT="$(abspath "$OSXCROSS_OUT")"
  OSXCROSS_SRC_DIR="$(abspath "$OSXCROSS_SRC_DIR")"
  check_space "$OSXCROSS_SRC_DIR" 45 "osxcross SDK packaging"

  # A marker so we only pick up tarballs written by this run.
  stamp="$(mktemp "${TMPDIR:-/tmp}/macbox-sdk-stamp.XXXXXX")"
  trap 'rm -f "$stamp"' EXIT

  if [ "$INPUT_KIND" = xip ]; then
    info "osxcross: tools/gen_sdk_package_pbzx.sh $INPUT (this takes a while)"
    (cd "$OSXCROSS_SRC_DIR" && bash ./tools/gen_sdk_package_pbzx.sh "$INPUT")
  else
    # gen_sdk_package.sh on Linux looks for an Xcode*.app inside $XCODEDIR
    # (tools/gen_sdk_package.sh:64-118), so XCODEDIR is the app's parent directory.
    case "$(basename "$INPUT")" in
      Xcode*.app) ;;
      *) die "osxcross needs the app bundle to be named Xcode*.app (got $(basename "$INPUT"))" ;;
    esac
    info "osxcross: XCODEDIR=$(dirname "$INPUT") tools/gen_sdk_package.sh"
    (cd "$OSXCROSS_SRC_DIR" && XCODEDIR="$(dirname "$INPUT")" bash ./tools/gen_sdk_package.sh)
  fi

  moved=0
  for f in "$OSXCROSS_SRC_DIR"/MacOSX*.sdk.tar.*; do
    [ -f "$f" ] || continue
    [ "$f" -nt "$stamp" ] || continue
    mv -f "$f" "$OSXCROSS_OUT/"
    info "osxcross SDK tarball: $OSXCROSS_OUT/$(basename "$f")"
    moved=$((moved + 1))
  done
  [ "$moved" -gt 0 ] || die "osxcross finished but produced no MacOSX*.sdk.tar.* in $OSXCROSS_SRC_DIR"
  cat <<EOF

Next steps for osxcross:
  * Private image:  docker buildx build -f docker/Dockerfile --build-context sdk=$OSXCROSS_OUT -t <private-registry>/macbox .
  * Or in place:    cp $OSXCROSS_OUT/MacOSX*.sdk.tar.* $OSXCROSS_SRC_DIR/tarballs/ && \\
                    (cd $OSXCROSS_SRC_DIR && UNATTENDED=1 BUILD_FLAVOR=llvm TARGET_DIR=/opt/osxcross ./build.sh)
EOF
fi

info "Done. Reminder: these SDKs are Apple software; keep them out of public images and repositories."
