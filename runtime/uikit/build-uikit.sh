#!/usr/bin/env bash
# build-uikit.sh - reproducible build of Darling's UIKit plus the macbox extension, on Linux.
#
#   build-uikit.sh [all|fetch|sdk|framework]     (default: all)
#
# Environment (all optional):
#   UIKIT_WORK   scratch dir for the pinned git checkouts   (default ~/uikit-work)
#   UIKIT_OUT    output dir                                   (default ~/uikit-out)
#   UIKIT_NO_EXT=1     build upstream UIKit without runtime/uikit/ext (A/B checks)
#   UIKIT_NO_COMPAT=1  build without runtime/uikit/compat
#
# Steps
#   fetch      Darling tag $DARLING_SDK_TAG (shallow) + only the submodules that its SDK header
#              symlinks point into, found by resolving dangling links until none can be resolved
#              (multi-hop and nested submodules included). Every checkout is verified against
#              pins.env / submodules.lock. Darling HEAD $DARLING_UIKIT_COMMIT sparse
#              (src/frameworks/UIKit, tests/src).
#   sdk        $UIKIT_OUT/sdk: a dereferenced, self-contained copy of the header tree
#              (usr/include, framework-include, framework-private-include) - about 1/10 of the
#              checkout, so the git trees can be deleted afterwards (the E2B template does).
#   framework  $UIKIT_OUT/UIKit.framework (install name
#              /System/iOSSupport/System/Library/Frameworks/UIKit.framework/Versions/A/UIKit)
#              from upstream's 21 .m files + ext/*.m + compat/*.m, and
#              $UIKIT_OUT/UIKit-ios-path.framework, a re-export stub with the iOS SDK install name
#              /System/Library/Frameworks/UIKit.framework/UIKit (what iOS-simulator apps link).
#              $UIKIT_OUT/include holds the UIKit headers apps compile against (upstream + ext).
#
# Toolchain: Ubuntu clang-18 + ld64.lld only. The compile defines mirror darling
# src/CMakeLists.txt (including -DPLATFORM_MacOSX, which selects the x86_64 symbol variants in
# sys/cdefs.h; without it pthread calls bind to i386-only "$UNIX2003" names). Libraries are the
# installed Darling dylibs under /usr/libexec/darling. No Apple SDK, Xcode or CLT is used.
set -euo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)   # resolve /usr/local/bin symlinks
# shellcheck source=pins.env
. "$HERE/pins.env"
WORK=${UIKIT_WORK:-$HOME/uikit-work}
OUT=${UIKIT_OUT:-$HOME/uikit-out}
DL=${DARLING_ROOT:-/usr/libexec/darling}
CLANG=$(command -v clang-18 || command -v clang)
LD=$(command -v ld64.lld || ls /usr/lib/llvm-*/bin/ld64.lld 2>/dev/null | sort -V | tail -1)
DT=$WORK/darling-sdk        # tag checkout
DH=$WORK/darling-uikit      # HEAD sparse checkout
SDKREL=Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk
EXCLUDE_SUBMODULES='WebKit|openjdk|python|ruby|perl'   # huge, and no UIKit/app header needs them
log() { printf '[build-uikit] %s\n' "$*" >&2; }
die() { log "ERROR: $*"; exit 1; }
ms() { echo $(( ($(date +%s%N) - $1) / 1000000 )); }

verify_head() { # dir sha
	local got; got=$(git -C "$1" rev-parse HEAD)
	[ "$got" = "$2" ] || die "$1 is at $got, expected pinned $2"
}

dangling() { find -L "$DT/$SDKREL" "$DT/framework-include" "$DT/framework-private-include" -type l 2>/dev/null; }

# All submodule paths (relative to $DT) declared by the superproject and by initialized submodules.
submodule_paths() {
	(cd "$DT" && git config -f .gitmodules --get-regexp '^submodule\..*\.path$' | awk '{print $2}')
	(cd "$DT" && git submodule foreach --quiet --recursive \
		'if [ -f .gitmodules ]; then git config -f .gitmodules --get-regexp "^submodule\..*\.path\$" | sed "s|^[^ ]* |$displaypath/|"; fi')
}

fetch() {
	local s; s=$(date +%s%N)
	mkdir -p "$WORK"
	if [ ! -d "$DT/.git" ]; then
		git clone -q --depth 1 --branch "$DARLING_SDK_TAG" "$DARLING_REPO" "$DT"
	fi
	verify_head "$DT" "$DARLING_SDK_COMMIT"
	# Resolve dangling header links to the submodule that would provide them; init those; repeat
	# (a link can point into a submodule whose own links point into a nested one).
	local round=0 before after
	while :; do
		round=$((round + 1))
		before=$(dangling | wc -l)
		local paths want=()
		paths=$(submodule_paths | sort -u)
		while read -r t; do
			[ -n "$t" ] || continue
			local rel=${t#"$DT"/} best=""
			while read -r p; do
				case "$rel/" in "$p"/*) [ ${#p} -gt ${#best} ] && best=$p ;; esac
			done <<<"$paths"
			[ -n "$best" ] && want+=("$best")
		done < <(dangling | while read -r l; do readlink -m "$l"; done)
		mapfile -t want < <(printf '%s\n' "${want[@]:-}" | grep -v '^$' | grep -v -E "$EXCLUDE_SUBMODULES" | sort -u)
		local todo=()
		for p in "${want[@]:-}"; do
			[ -n "$p" ] || continue
			[ -e "$DT/$p/.git" ] || todo+=("$p")
		done
		[ ${#todo[@]} -gt 0 ] || break
		log "round $round: $before dangling links; init ${#todo[@]} submodules: ${todo[*]}"
		for p in "${todo[@]}"; do
			# the owning repo is the longest initialized prefix of p (superproject or a submodule)
			local owner="" o
			for o in $(cd "$DT" && git submodule foreach --quiet --recursive 'echo $displaypath'); do
				case "$p/" in "$o"/*) [ ${#o} -gt ${#owner} ] && owner=$o ;; esac
			done
			if [ -z "$owner" ]; then
				(cd "$DT" && git submodule update --init --depth 1 -- "$p" >/dev/null 2>&1) || log "warn: init $p failed"
			else
				(cd "$DT/$owner" && git submodule update --init --depth 1 -- "${p#"$owner"/}" >/dev/null 2>&1) || log "warn: init $p failed"
			fi
		done
		after=$(dangling | wc -l)
		[ "$after" -lt "$before" ] || break
		[ $round -lt 6 ] || break
	done
	# Pin check: the submodule SHAs are the tag's gitlinks; record them and compare with the lock.
	(cd "$DT" && git submodule status --recursive | awk '$1 !~ /^-/ {sub(/^[+U ]/,"",$1); print $1, $2}' | sort -k2) > "$WORK/submodules.lock"
	if [ -f "$HERE/submodules.lock" ]; then
		diff -u "$HERE/submodules.lock" "$WORK/submodules.lock" >&2 || die "submodule set differs from $HERE/submodules.lock"
	else
		log "no $HERE/submodules.lock yet; generated $WORK/submodules.lock (commit it)"
	fi
	local left; left=$(dangling | wc -l)
	log "SDK tag $DARLING_SDK_COMMIT, $(wc -l < "$WORK/submodules.lock") submodules, $left dangling links left (see README)"
	dangling | while read -r l; do printf '%s -> %s\n' "${l#"$DT"/}" "$(readlink "$l")"; done > "$WORK/dangling.txt"

	if [ ! -d "$DH/.git" ]; then
		git clone -q --filter=blob:none --sparse --no-checkout "$DARLING_REPO" "$DH"
		git -C "$DH" sparse-checkout set src/frameworks/UIKit tests/src
	fi
	git -C "$DH" checkout -q "$DARLING_UIKIT_COMMIT"
	verify_head "$DH" "$DARLING_UIKIT_COMMIT"
	log "fetch done in $(ms "$s") ms"
}

sdk() {
	local s; s=$(date +%s%N)
	[ -d "$DT/$SDKREL" ] || die "run fetch first"
	rm -rf "$OUT/sdk"; mkdir -p "$OUT/sdk/usr"
	# -L dereferences; dangling links make cp report errors, which are expected and counted.
	cp -rL "$DT/$SDKREL/usr/include" "$OUT/sdk/usr/include" 2>/dev/null || true
	cp -rL "$DT/framework-include" "$OUT/sdk/framework-include" 2>/dev/null || true
	cp -rL "$DT/framework-private-include" "$OUT/sdk/framework-private-include" 2>/dev/null || true
	echo "$DARLING_SDK_TAG $DARLING_SDK_COMMIT" > "$OUT/sdk/VERSION"
	log "sdk: $(find "$OUT/sdk" -type f | wc -l) files, $(du -sh "$OUT/sdk" | cut -f1), $(ms "$s") ms"
}

# Compile flags shared by UIKit, tests and apps (macOS target). Mirrors darling src/CMakeLists.txt.
cflags() {
	local res; res=$("$CLANG" -print-resource-dir)/include
	echo "-target x86_64-apple-macos11.0 -nostdinc -isystem $res -I$OUT/sdk/usr/include \
 -I$OUT/sdk/framework-include -I$OUT/sdk/framework-private-include \
 -DDARLING -D__APPLE__ -D__DYNAMIC__ -D__MACH__ -D_DARWIN_C_SOURCE -D_POSIX_C_SOURCE -DDARWIN \
 -DTARGET_OS_MAC=1 -DPLATFORM_MacOSX -fobjc-arc -fblocks -O1 -fno-stack-check -fno-stack-protector \
 -Wno-everything"
}

framework() {
	local U=$DH/src/frameworks/UIKit s n=0 CF
	[ -d "$U/src" ] || die "run fetch first"
	[ -d "$OUT/sdk/usr/include" ] || die "run sdk first"
	CF=$(cflags)
	rm -rf "$OUT/obj" "$OUT/include" "$OUT/UIKit.framework" "$OUT/UIKit-ios-path.framework"
	mkdir -p "$OUT/obj" "$OUT/include/UIKit"
	# Headers apps see: upstream's, then ours (ext/include/UIKit), then an umbrella that adds ours.
	cp "$U"/include/UIKit/*.h "$OUT/include/UIKit/"
	local extra=""
	if [ "${UIKIT_NO_EXT:-0}" != 1 ] && [ -d "$HERE/ext/include/UIKit" ]; then
		cp "$HERE"/ext/include/UIKit/*.h "$OUT/include/UIKit/"
		for h in "$HERE"/ext/include/UIKit/*.h; do extra="$extra#import <UIKit/$(basename "$h")>\n"; done
	fi
	[ "${UIKIT_NO_COMPAT:-0}" = 1 ] || cp "$HERE/compat/compat_darling_20260608.h" "$OUT/include/UIKit/MacboxCompat.h"
	if [ -n "$extra" ]; then
		sed -i "s|^#endif /\* UIKIT_UIKIT_H \*/|/* macbox runtime/uikit extension */\n${extra}\n#endif /* UIKIT_UIKIT_H */|" "$OUT/include/UIKit/UIKit.h"
		grep -q 'macbox runtime/uikit extension' "$OUT/include/UIKit/UIKit.h" || die "could not extend UIKit.h"
	fi
	local srcs=("$U"/src/*.m) inc=()
	[ "${UIKIT_NO_EXT:-0}" = 1 ] || srcs+=("$HERE"/ext/*.m)
	if [ "${UIKIT_NO_COMPAT:-0}" != 1 ]; then srcs+=("$HERE"/compat/*.m); inc=(-include "$HERE/compat/compat_darling_20260608.h"); fi
	s=$(date +%s%N)
	local pids=() f
	for f in "${srcs[@]}"; do
		n=$((n + 1))
		local o; o=$OUT/obj/$(basename "$f" .m).o
		# shellcheck disable=SC2086
		( "$CLANG" $CF "${inc[@]}" -I"$OUT/include" -I"$U/src" -c "$f" -o "$o" 2>"${o%.o}.err" \
			|| { echo "COMPILE FAIL $f" >&2; grep -m8 error: "${o%.o}.err" >&2; exit 1; } ) &
		pids+=($!)
	done
	local fail=0 p; for p in "${pids[@]}"; do wait "$p" || fail=1; done
	[ $fail = 0 ] || die "UIKit compile failed"
	log "compile: $n files in $(ms "$s") ms ($(nproc) jobs)"
	local FW=$OUT/UIKit.framework
	mkdir -p "$FW/Versions/A/Headers"
	s=$(date +%s%N)
	"$LD" -dylib -arch x86_64 -platform_version macos 11.0 11.0 -syslibroot "$DL" \
		-F/System/Library/Frameworks -L/usr/lib \
		-install_name /System/iOSSupport/System/Library/Frameworks/UIKit.framework/Versions/A/UIKit \
		-current_version 1.0 -compatibility_version 1.0 \
		-o "$FW/Versions/A/UIKit" "$OUT"/obj/*.o \
		-framework Foundation -framework AppKit -framework CoreFoundation -framework CoreGraphics \
		-framework ImageIO -framework QuartzCore -lobjc -lSystem
	log "link: $(ms "$s") ms"
	cp "$OUT"/include/UIKit/*.h "$FW/Versions/A/Headers/"
	ln -sfn A "$FW/Versions/Current"; ln -sfn Versions/Current/UIKit "$FW/UIKit"; ln -sfn Versions/Current/Headers "$FW/Headers"

	# iOS-path stub: iOS-simulator apps link /System/Library/Frameworks/UIKit.framework/UIKit.
	local ST=$OUT/UIKit-ios-path.framework
	mkdir -p "$ST"
	echo 'int macbox_uikit_ios_path_stub;' > "$OUT/obj/stub.c"
	"$CLANG" -target x86_64-apple-macos11.0 -c "$OUT/obj/stub.c" -o "$OUT/obj/stub.c.o"
	"$LD" -dylib -arch x86_64 -platform_version macos 11.0 11.0 -syslibroot "$DL" \
		-install_name /System/Library/Frameworks/UIKit.framework/UIKit \
		-reexport_library "$FW/Versions/A/UIKit" -o "$ST/UIKit" "$OUT/obj/stub.c.o" -lSystem
	rm -f "$OUT/obj/stub.c.o"

	local und; und=$(llvm-nm-18 -u "$FW/Versions/A/UIKit" | grep -c 'UNIX2003' || true)
	[ "$und" = 0 ] || die "UIKit imports \$UNIX2003 symbols"
	{
		echo "darling_uikit_commit=$DARLING_UIKIT_COMMIT"
		echo "darling_sdk_commit=$DARLING_SDK_COMMIT"
		echo "ext=$([ "${UIKIT_NO_EXT:-0}" = 1 ] && echo no || echo yes) compat=$([ "${UIKIT_NO_COMPAT:-0}" = 1 ] && echo no || echo yes)"
		echo "clang=$("$CLANG" --version | head -1)"
		echo "sha256=$(sha256sum "$FW/Versions/A/UIKit" | cut -d' ' -f1)"
		echo "size=$(stat -c %s "$FW/Versions/A/UIKit")"
		echo "objc_classes=$(llvm-nm-18 -gU "$FW/Versions/A/UIKit" | grep -c '_OBJC_CLASS_\$_')"
	} > "$OUT/BUILDINFO"
	cat "$OUT/BUILDINFO" >&2
}

cmd=${1:-all}
case "$cmd" in
	fetch) fetch ;;
	sdk) sdk ;;
	framework) framework ;;
	all) T0=$(date +%s%N); fetch; sdk; framework; log "all done in $(ms "$T0") ms" ;;
	*) sed -n '2,30p' "$0"; exit 1 ;;
esac
