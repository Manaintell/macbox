#!/bin/bash
# check-combine-symbols.sh - which Combine symbols that apps import does a built Combine.framework export?
# Exact mangled names; a symbol counts only if Combine itself (or a library it re-exports) defines it.
# usage: check-combine-symbols.sh <Combine Mach-O> <imports.tsv>...
#   imports.tsv = research/real-apps/data/imports/<app>.tsv ("<library leaf>\t<symbol>\t<weak>", from dyld_info)
# Needs llvm-nm-18 (Linux) or llvm-nm.
set -euo pipefail
NM=$(command -v llvm-nm-18 || command -v llvm-nm)
LIB=$1; shift
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
"$NM" -gUj --arch=x86_64 "$LIB" | sort -u >"$TMP/have"
awk -F'\t' '$1=="Combine"{print $2}' "$@" | sort -u >"$TMP/need"
echo "Combine exports $(wc -l <"$TMP/have") names; apps import $(wc -l <"$TMP/need") distinct Combine symbols; exported: $(comm -12 "$TMP/need" "$TMP/have" | wc -l)"
comm -23 "$TMP/need" "$TMP/have" | sed 's/^/MISSING /'
