#!/usr/bin/env bash
# package-release.sh - package the macbox release binaries for one target.
#
#   scripts/ci/package-release.sh <TARGET> <VERSION> [BIN_DIR] [OUT_DIR]
#
#   TARGET   Rust target triple, e.g. x86_64-unknown-linux-gnu
#   VERSION  release version, e.g. v0.1.0 (the git tag)
#   BIN_DIR  directory holding the built `macbox` and `macboxd` (default target/<TARGET>/release)
#   OUT_DIR  output directory (default dist)
#
# Produces:
#   OUT_DIR/macbox-<VERSION>-<TARGET>.tar.gz          macbox-<VERSION>-<TARGET>/{macbox,macboxd,
#                                                      README.md,DEPLOY.md}
#   OUT_DIR/macbox-<VERSION>-<TARGET>.tar.gz.sha256   "<sha256>  <file name>" (sha256sum format)
#
# The archive contains no Apple software: only the two macbox binaries and docs.
# Works on Linux (sha256sum) and macOS (shasum -a 256).

set -euo pipefail

die() { printf 'package-release: %s\n' "$*" >&2; exit 1; }

[ "$#" -ge 2 ] && [ "$#" -le 4 ] || die "usage: $0 <TARGET> <VERSION> [BIN_DIR] [OUT_DIR]"
TARGET="$1"
VERSION="$2"
BIN_DIR="${3:-target/$TARGET/release}"
OUT_DIR="${4:-dist}"

case "$TARGET" in
  ''|*[!A-Za-z0-9_.-]*) die "invalid target triple: '$TARGET'" ;;
esac
case "$VERSION" in
  ''|*[!A-Za-z0-9_.+-]*) die "invalid version: '$VERSION'" ;;
esac

ROOT="$(cd "$(dirname "$0")/../.." && pwd -P)"

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{ print $1 }'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{ print $1 }'
  else
    die "neither sha256sum nor shasum is installed"
  fi
}

for bin in macbox macboxd; do
  [ -f "$BIN_DIR/$bin" ] || die "missing $BIN_DIR/$bin (build with: cargo build --release --locked --target $TARGET --bin macbox --bin macboxd)"
  [ -x "$BIN_DIR/$bin" ] || die "$BIN_DIR/$bin is not executable"
done

name="macbox-${VERSION}-${TARGET}"
mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd -P)"
stage="$(mktemp -d "${TMPDIR:-/tmp}/macbox-pkg.XXXXXX")"
trap 'rm -rf "$stage"' EXIT

mkdir -p "$stage/$name"
install -m 0755 "$BIN_DIR/macbox" "$stage/$name/macbox"
install -m 0755 "$BIN_DIR/macboxd" "$stage/$name/macboxd"
for doc in README.md docs/DEPLOY.md; do
  if [ -f "$ROOT/$doc" ]; then
    install -m 0644 "$ROOT/$doc" "$stage/$name/$(basename "$doc")"
  fi
done

archive="$OUT_DIR/$name.tar.gz"
# Deterministic-ish archive: fixed owner, sorted entries where tar supports it.
if tar --version 2>/dev/null | grep -q 'GNU tar'; then
  tar -C "$stage" --sort=name --owner=0 --group=0 --numeric-owner -czf "$archive" "$name"
else
  tar -C "$stage" -czf "$archive" "$name"
fi

sum="$(sha256 "$archive")"
printf '%s  %s\n' "$sum" "$(basename "$archive")" > "$archive.sha256"
printf '%s\n%s\n' "$archive" "$archive.sha256"
