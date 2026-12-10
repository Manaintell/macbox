#!/usr/bin/env bash
# Compile every darwin-bins test with mac-cc and run it under Darling.
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Usage: run_tests.sh [test-name ...]       (default: all)
# Env:   BUILD_DIR   where binaries/outputs go (default: mktemp -d)
#        RUN_TIMEOUT per-test timeout in seconds (default 90)
#        GUI_HOLD    seconds a GUI test keeps its window up after READY (default 4)
#
# For each <name>.{c,m}: stdout must equal <name>.expected, the exit status
# must equal <name>.exitcode, and an NSLog line matching <name>.log_regex (if
# present) must appear on stdout or stderr; such lines are excluded from the diff.
# Optional per-test files:
#   <name>.flags  extra mac-cc flags (one line), e.g. "-fobjc-arc -framework AppKit"
#   <name>.gui    marks a GUI test, lines "ready=<ERE>" and "min_colours=<n>". It runs
#                 under Xvfb (-extension MIT-SHM, i.e. shared memory off) with
#                 MACBOX_HOLD_SECONDS=$GUI_HOLD; once a stdout line matches `ready`
#                 the root window is captured with ImageMagick `import`, and the test
#                 fails unless the screenshot has at least min_colours distinct colours.
# Default test list: hello files objc_foundation appkit_window, then every other
# *.c / *.m here in name order.
set -uo pipefail

here="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
# Build the compat libraries with -Werror here (they are -Wall only for users).
export MACBOX_COMPAT_STRICT=1
MAC_CC="${MAC_CC:-$here/../../scripts/mac-cc}"
BUILD_DIR="${BUILD_DIR:-$(mktemp -d /tmp/macbox-darwin-bins.XXXXXX)}"
RUN_TIMEOUT="${RUN_TIMEOUT:-90}"
mkdir -p "$BUILD_DIR"
BUILD_DIR="$(cd "$BUILD_DIR" && pwd)"
# Darling exposes the Linux root at /Volumes/SystemRoot.
DBUILD="/Volumes/SystemRoot$BUILD_DIR"

command -v darling >/dev/null || { echo "darling not installed"; exit 2; }

# IMPORTANT: start Darling's daemons (darlingserver, launchd, shellspawn) with
# stdin/stdout/stderr detached. The first `darling` invocation forks those
# long-lived daemons and they inherit its stdio. If that stdio is a pipe (as in
# CI runners, E2B commands.run, subprocess.run(capture_output=True)), the reader
# never sees EOF and the very first command appears to hang forever.
ms() { echo $(( $(date +%s%N) / 1000000 )); }
t0=$(ms)
darling shell true </dev/null >/dev/null 2>&1
echo "darling prewarm: $(( $(ms) - t0 )) ms"

tests=("$@")
if [[ ${#tests[@]} -eq 0 ]]; then
  tests=(hello files objc_foundation appkit_window)
  for f in "$here"/*.c "$here"/*.m; do
    n="$(basename "${f%.*}")"
    [[ " ${tests[*]} " == *" $n "* ]] || tests+=("$n")
  done
fi

xvfb_pid=""
cleanup() { [[ -n "$xvfb_pid" ]] && kill "$xvfb_pid" 2>/dev/null; }
trap cleanup EXIT

ensure_display() {
  if [[ -n "${DISPLAY:-}" ]]; then return 0; fi
  command -v Xvfb >/dev/null || return 1
  # MIT-SHM must be off: Darling runs the app in its own IPC namespace, so the
  # X shared-memory path fails and windows stay black (finding from
  # runtime/gui/run-gui-app.sh; reproduced here: with MIT-SHM the screenshot is
  # 1 colour). Without it the client falls back to XPutImage.
  Xvfb :99 -screen 0 1024x768x24 -nolisten tcp -extension MIT-SHM </dev/null >"$BUILD_DIR/xvfb.log" 2>&1 &
  xvfb_pid=$!
  export DISPLAY=:99
  for _ in $(seq 1 50); do
    if command -v xdpyinfo >/dev/null; then xdpyinfo >/dev/null 2>&1 && return 0; else [[ -e /tmp/.X11-unix/X99 ]] && return 0; fi
    sleep 0.1
  done
  return 1
}

pass=0; fail=0; skip=0
results=()

# Locate LLVM tools for the Mach-O checks.
llvm_tool() { command -v "$1" 2>/dev/null || ls /usr/lib/llvm-*/bin/"$1" 2>/dev/null | tail -1; }
OBJDUMP="$(llvm_tool llvm-objdump)"; OTOOL="$(llvm_tool llvm-otool)"
MARKER_BYTES='MacboxTestBuild=true'

# has_marker <macho>: the __TEXT,__macbox_test section exists and holds the marker.
has_marker() {
  [[ -n "$OBJDUMP" ]] || return 1
  "$OBJDUMP" --macho --section=__TEXT,__macbox_test --full-contents "$1" 2>/dev/null | grep -q 'Contents of (__TEXT,__macbox_test) section' &&
    LC_ALL=C grep -aq "$MARKER_BYTES" "$1"
}

check() { # check <name> <command...>
  local n="$1"; shift
  if "$@" >"$BUILD_DIR/check-$n.log" 2>&1; then
    echo "ok   toolchain: $n"; pass=$((pass+1)); results+=("PASS toolchain:$n")
  else
    echo "FAIL toolchain: $n"; sed 's/^/  /' "$BUILD_DIR/check-$n.log"
    fail=$((fail+1)); results+=("FAIL toolchain:$n")
  fi
}

# --- toolchain checks (only when running the full suite) -------------------
if [[ $# -eq 0 ]]; then
  echo "=== toolchain checks"
  tc="$BUILD_DIR/tc"; mkdir -p "$tc"
  printf '#include <stdio.h>\nint main(void){puts("tc ok");return 0;}\n' >"$tc/t.c"
  printf '#import <Foundation/Foundation.h>\nint f(void){ @autoreleasepool { NSArray *a=@[@1,@2]; return (int)a.count; } }\n' >"$tc/f.m"
  printf 'int f(void);\n#include <stdio.h>\nint main(void){printf("two-step %%d\\n", f());return 0;}\n' >"$tc/m.c"
  # 1. LC_BUILD_VERSION is macos 11.0 (clang passes -platform_version to lld).
  check build_version sh -c "'$MAC_CC' -o '$tc/t' '$tc/t.c' && '$OTOOL' -l '$tc/t' | grep -A4 LC_BUILD_VERSION | tee /dev/stderr | grep -q 'minos 11.0'"
  # 2. The test-build marker survives -O2 -dead_strip and the binary still runs.
  check marker_dead_strip sh -c "'$MAC_CC' -O2 -Wl,-dead_strip -o '$tc/ds' '$tc/t.c' && '$OBJDUMP' --macho --section=__TEXT,__macbox_test --full-contents '$tc/ds' && LC_ALL=C grep -aq '$MARKER_BYTES' '$tc/ds' && [ \"\$(timeout $RUN_TIMEOUT darling shell '/Volumes/SystemRoot$tc/ds' </dev/null 2>/dev/null)\" = 'tc ok' ]"
  # 3. Two-step build: ObjC object compiled with -c, linked from a C main (needs -lobjc on every link).
  check two_step_objc sh -c "'$MAC_CC' -fobjc-arc -c -o '$tc/f.o' '$tc/f.m' && '$MAC_CC' -c -o '$tc/m.o' '$tc/m.c' && '$MAC_CC' -framework Foundation -o '$tc/two' '$tc/m.o' '$tc/f.o' && [ \"\$(timeout $RUN_TIMEOUT darling shell '/Volumes/SystemRoot$tc/two' </dev/null 2>/dev/null)\" = 'two-step 2' ]"
  # 4. Links against Darling's libSystem (and libobjc), nothing else.
  check load_commands sh -c "'$OTOOL' -L '$tc/t' | tee /dev/stderr | grep -q '/usr/lib/libSystem.B.dylib'"
  # 5. mac-bundle writes MacboxTestBuild=true into Info.plist.
  # 6. The compat library is force-loaded for AppKit links: the category that
  #    supplies +[NSTextField labelWithString:] (absent from Darling) is in the binary.
  printf '#import <AppKit/AppKit.h>\nint main(void){ @autoreleasepool { return [NSTextField labelWithString:@"x"] ? 0 : 1; } }\n' >"$tc/lbl.m"
  check compat_appkit_linked sh -c "MACBOX_CC_VERBOSE=1 '$MAC_CC' -fobjc-arc -framework AppKit -o '$tc/lbl' '$tc/lbl.m' 2>&1 | grep -q 'force_load.*libmacbox_compat_appkit.a' && '$(dirname "$OBJDUMP")/llvm-nm' '$tc/lbl' | tee /dev/stderr | grep -q 'NSTextField(MacboxCompat) labelWithString:'"
  # 7. ...and never for plain C links (no Foundation/AppKit, so nothing to add).
  check compat_not_for_c sh -c "out=\$(MACBOX_CC_VERBOSE=1 '$MAC_CC' -o '$tc/t2' '$tc/t.c' 2>&1) && echo \"\$out\" && ! echo \"\$out\" | grep -q force_load"
  check bundle_plist sh -c "'$here/../../scripts/mac-bundle' '$tc/t' org.macbox.tc '$tc/T.app' >/dev/null && grep -A1 '<key>MacboxTestBuild</key>' '$tc/T.app/Contents/Info.plist' | tee /dev/stderr | grep -q '<true/>'"
fi
for name in "${tests[@]}"; do
  src=""
  for ext in c m; do [[ -f "$here/$name.$ext" ]] && src="$here/$name.$ext"; done
  [[ -n "$src" ]] || { echo "no source for $name"; fail=$((fail+1)); results+=("FAIL $name (no source)"); continue; }

  flags=()
  case "$name" in
    objc_foundation) flags=(-fobjc-arc -framework Foundation) ;;
    appkit_window)   flags=(-fobjc-arc -framework AppKit) ;;
  esac
  [[ -f "$here/$name.flags" ]] && read -r -a flags <"$here/$name.flags"
  gui=0; ready_re=""; min_colours=3
  if [[ -f "$here/$name.gui" ]]; then
    gui=1
    ready_re="$(sed -n 's/^ready=//p' "$here/$name.gui")"
    min_colours="$(sed -n 's/^min_colours=//p' "$here/$name.gui")"
    : "${min_colours:=3}"
  fi
  args=()
  [[ "$name" == files ]] && args=("$DBUILD")

  echo "=== $name"
  if ! "$MAC_CC" -O1 -Wall -Werror "${flags[@]}" -o "$BUILD_DIR/$name" "$src" 2>"$BUILD_DIR/$name.cc.log"; then
    echo "compile FAILED:"; cat "$BUILD_DIR/$name.cc.log"
    fail=$((fail+1)); results+=("FAIL $name (compile)"); continue
  fi
  file "$BUILD_DIR/$name" 2>/dev/null | sed 's/^/  /'
  if ! has_marker "$BUILD_DIR/$name"; then
    echo "  missing __TEXT,__macbox_test marker"
    fail=$((fail+1)); results+=("FAIL $name (no test-build marker)"); continue
  fi
  echo "  marker: __TEXT,__macbox_test present"

  if (( gui )); then
    if ! ensure_display; then echo "SKIP: no DISPLAY and no Xvfb"; skip=$((skip+1)); results+=("SKIP $name"); continue; fi
    if ! command -v import >/dev/null || ! command -v identify >/dev/null; then
      echo "SKIP: GUI test needs ImageMagick (import, identify) for its screenshot check"
      skip=$((skip+1)); results+=("SKIP $name (no ImageMagick)"); continue
    fi
  fi

  start=$(ms)
  rm -f "$BUILD_DIR/$name.colors" "$BUILD_DIR/$name.png"
  if (( gui )); then
    MACBOX_HOLD_SECONDS="${GUI_HOLD:-4}" timeout "$RUN_TIMEOUT" darling shell "$DBUILD/$name" "${args[@]}" \
      </dev/null >"$BUILD_DIR/$name.out" 2>"$BUILD_DIR/$name.err" &
    rpid=$!
    for _ in $(seq 1 600); do
      grep -Eq "$ready_re" "$BUILD_DIR/$name.out" 2>/dev/null && break
      kill -0 "$rpid" 2>/dev/null || break
      sleep 0.1
    done
    sleep 1.5
    colors=0
    if import -window root "$BUILD_DIR/$name.png" 2>/dev/null; then
      colors=$(identify -format '%k' "$BUILD_DIR/$name.png" 2>/dev/null || echo 0)
      echo "  screenshot: $BUILD_DIR/$name.png (distinct colours: $colors, need >= $min_colours)"
    else
      echo "  screenshot: FAILED (X capture failed)"
    fi
    echo "$colors" >"$BUILD_DIR/$name.colors"
    wait "$rpid"; rc=$?
  else
    timeout "$RUN_TIMEOUT" darling shell "$DBUILD/$name" "${args[@]}" \
      </dev/null >"$BUILD_DIR/$name.out" 2>"$BUILD_DIR/$name.err"
    rc=$?
  fi
  elapsed="$(( $(ms) - start ))ms"

  ok=1; why=()
  want_rc=$(cat "$here/$name.exitcode" 2>/dev/null || echo 0)
  [[ "$rc" == "$want_rc" ]] || { ok=0; why+=("exit $rc != $want_rc"); }
  # NSLog lines (<name>.log_regex) are timestamped, so they are removed from
  # stdout before the diff and checked separately. Apple's NSLog writes to
  # stderr; Darling's (observed, v0.1.20260608) writes to stdout -- accept either.
  # Darling's Cocotron AppKit also NSLogs diagnostics ("MapNotify", "... unimplemented
  # in ..."), so every NSLog-formatted line is dropped from the compared stdout.
  nslog_re='^[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9:.]+ [^ ]+\[[0-9]+:[0-9a-f]+\] '
  cmp_out="$BUILD_DIR/$name.out.nolog"
  grep -Ev "$nslog_re" "$BUILD_DIR/$name.out" >"$cmp_out"
  if (( gui )); then
    if ! grep -Eq "$ready_re" "$BUILD_DIR/$name.out"; then ok=0; why+=("no READY line (/$ready_re/)"); fi
    if (( $(cat "$BUILD_DIR/$name.colors") < min_colours )); then
      ok=0; why+=("screenshot is blank ($(cat "$BUILD_DIR/$name.colors") colours < $min_colours)")
    fi
  fi
  if [[ -f "$here/$name.log_regex" ]]; then
    if ! cat "$BUILD_DIR/$name.out" "$BUILD_DIR/$name.err" | grep -Eq -f "$here/$name.log_regex"; then
      ok=0; why+=("NSLog line not found")
    fi
  fi
  if ! diff -u "$here/$name.expected" "$cmp_out" >"$BUILD_DIR/$name.diff"; then
    ok=0; why+=("stdout differs")
  fi

  echo "--- stdout (exit $rc, ${elapsed})"; sed 's/^/  /' "$BUILD_DIR/$name.out"
  if (( ok )); then
    pass=$((pass+1)); results+=("PASS $name (${elapsed})")
  else
    fail=$((fail+1)); results+=("FAIL $name: ${why[*]}")
    echo "--- diff"; cat "$BUILD_DIR/$name.diff"
    echo "--- stderr (tail)"; tail -20 "$BUILD_DIR/$name.err"
  fi
done

echo
echo "=== summary (build dir: $BUILD_DIR)"
printf '%s\n' "${results[@]}"
echo "pass=$pass fail=$fail skip=$skip"
(( fail == 0 ))
