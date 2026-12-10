#!/usr/bin/env bash
# install-fonts.sh - install macbox's open font substitutes, the Apple-name fontconfig map, the SF
# Symbols fallback (icon fonts + map) and, if built, libmacbox-fonts.dylib. Every download is
# pinned in fonts.lock (URL at a tag/commit + SHA-256) and verified before use. No Apple font or
# SF Symbols artwork is downloaded or installed.
#
#   sudo install-fonts.sh [options]
#     --home DIR        macbox fonts home (icons/, symbols/, licenses/, lib/)   [/usr/local/share/macbox-fonts]
#     --font-dir DIR    where substitute fonts go (must be scanned by fontconfig) [/usr/local/share/fonts/macbox]
#     --conf-dir DIR    fontconfig conf.d                                          [/etc/fonts/conf.d]
#     --with-cjk        also Noto Sans CJK SC/JP (~50 MB)
#     --with-color-emoji also Noto Color Emoji (CBDT; Darling's AppKit cannot scale it, so off by default)
#     --with-test-fonts DIR   also the test fonts (Lobster, Lato, Roboto Slab, Font Awesome) into DIR
#     --cache DIR       download cache (reused, re-verified)                       [/var/cache/macbox-fonts]
#     --no-icons        skip the SF Symbols fallback
#     --shim PATH       install this libmacbox-fonts.dylib into <home>/lib (default: shim/build/ if present)
#     --only G1,G2      only fetch+place these lock groups (no conf, map, shim, fc-cache), e.g. --only test
#     --remove          remove everything this script installed
#
# Darling note: the Darling process's native libfontconfig reads the *Linux* /etc/fonts and Linux
# font directories, but HOME inside Darling is /Users/<user>, so per-user fontconfig files
# (~/.config/fontconfig, ~/.local/share/fonts) are not seen by Darling apps. Install system-wide.
set -euo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
HOME_DIR=/usr/local/share/macbox-fonts
FONT_DIR=/usr/local/share/fonts/macbox
CONF_DIR=/etc/fonts/conf.d
CACHE=/var/cache/macbox-fonts
LGROUPS="system icons"
TEST_DIR=""
SHIM=""
REMOVE=0
ONLY=0
while [ $# -gt 0 ]; do
	case "$1" in
		--home) HOME_DIR=$2; shift 2 ;;
		--font-dir) FONT_DIR=$2; shift 2 ;;
		--conf-dir) CONF_DIR=$2; shift 2 ;;
		--cache) CACHE=$2; shift 2 ;;
		--with-cjk) LGROUPS="$LGROUPS cjk"; shift ;;
		--with-color-emoji) LGROUPS="$LGROUPS coloremoji"; shift ;;
		--with-test-fonts) TEST_DIR=$2; LGROUPS="$LGROUPS test"; shift 2 ;;
		--no-icons) LGROUPS=${LGROUPS/icons/}; shift ;;
		--shim) SHIM=$2; shift 2 ;;
		--remove) REMOVE=1; shift ;;
		--only) LGROUPS=${2//,/ }; ONLY=1; shift 2 ;;
		-h|--help) sed -n '2,24p' "$0"; exit 0 ;;
		*) echo "install-fonts: unknown option $1" >&2; exit 2 ;;
	esac
done
CONF=$CONF_DIR/20-macbox-apple-font-map.conf
if [ $REMOVE = 1 ]; then
	rm -rf "$FONT_DIR" "$HOME_DIR"; rm -f "$CONF"; fc-cache -f >/dev/null 2>&1 || true
	echo "removed $FONT_DIR $HOME_DIR $CONF"; exit 0
fi
for t in curl sha256sum unzip tar fc-cache; do command -v $t >/dev/null || { echo "install-fonts: need $t" >&2; exit 1; }; done
mkdir -p "$CACHE"
[ $ONLY = 1 ] || mkdir -p "$FONT_DIR" "$HOME_DIR"/{icons,symbols,licenses,lib}
WORK=$(mktemp -d); trap 'rm -rf "$WORK"' EXIT

fetch() {   # sha url -> path of the verified file in the cache
	local sha=$1 url=$2 f="$CACHE/$1"
	if [ ! -f "$f" ] || [ "$(sha256sum "$f" | cut -d' ' -f1)" != "$sha" ]; then
		curl -fsSL --retry 3 -o "$f.part" "$url"
		local got; got=$(sha256sum "$f.part" | cut -d' ' -f1)
		[ "$got" = "$sha" ] || { rm -f "$f.part"; echo "install-fonts: SHA-256 mismatch for $url: got $got want $sha" >&2; exit 1; }
		mv "$f.part" "$f"
	fi
	echo "$f"
}

dest_for() {   # group file -> destination dir
	case "$1:$2" in
		*:LICENSE*|*:OFL.txt) echo "$HOME_DIR/licenses" ;;
		icons:*) echo "$HOME_DIR/icons" ;;
		test:*) echo "$TEST_DIR" ;;
		*) echo "$FONT_DIR" ;;
	esac
}

n=0
while read -r group sha type url members; do
	case "$group" in ''|\#*) continue ;; esac
	case " $LGROUPS " in *" $group "*) ;; *) continue ;; esac
	[ "$group" = test ] && mkdir -p "$TEST_DIR"
	src=$(fetch "$sha" "$url")
	tag=$(basename "$url"); tag=${tag%%.*}
	if [ "$type" = file ]; then
		b=$(basename "$url"); b=${b//%5B/[}; b=${b//%5D/]}
		install -m 0644 "$src" "$(dest_for "$group" "$b")/$b"; n=$((n + 1)); continue
	fi
	x="$WORK/$sha"; mkdir -p "$x"
	IFS=, read -r -a list <<<"$members"
	if [ "$type" = zip ]; then unzip -q -o "$src" "${list[@]}" -d "$x"; else tar xzf "$src" -C "$x" "${list[@]}"; fi
	for m in "${list[@]}"; do
		b=$(basename "$m")
		case "$b" in LICENSE*|OFL.txt) out="$tag-$b" ;; *) out=$b ;; esac
		install -m 0644 "$x/$m" "$(dest_for "$group" "$b")/$out"; n=$((n + 1))
	done
done <"$HERE/fonts.lock"

if [ $ONLY = 1 ]; then echo "fetched $n files (groups: $LGROUPS)"; exit 0; fi
install -m 0644 "$HERE"/licenses/*.txt "$HOME_DIR/licenses/"
case " $LGROUPS " in *" icons "*) install -m 0644 "$HERE/symbols/sf-symbols-map.json" "$HOME_DIR/symbols/" ;; esac
[ -z "$SHIM" ] && [ -f "$HERE/shim/build/libmacbox-fonts.dylib" ] && SHIM=$HERE/shim/build/libmacbox-fonts.dylib
[ -n "$SHIM" ] && install -m 0755 "$SHIM" "$HOME_DIR/lib/libmacbox-fonts.dylib"
mkdir -p "$CONF_DIR"
install -m 0644 "$HERE/conf/20-macbox-apple-font-map.conf" "$CONF"
fc-cache -f >/dev/null
echo "installed $n files; fonts in $FONT_DIR, home $HOME_DIR, conf $CONF${SHIM:+, shim $HOME_DIR/lib/libmacbox-fonts.dylib}"
for name in "SF Pro" "SF Mono" "Menlo" "New York" "Helvetica" "Helvetica Neue" "Times New Roman" "Georgia" "Courier New" "Avenir" "Apple Color Emoji" "PingFang SC" "San Francisco:bold"; do
	printf '  fc-match %-20s -> %s\n' "'$name'" "$(fc-match "$name")"
done
