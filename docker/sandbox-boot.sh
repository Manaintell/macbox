#!/bin/sh
# macbox-sandbox-boot - start command of the macbox E2B templates (templates/e2b): brings up the
# sandbox screen, then the Darling container, then writes the ready marker (darling-boot does).
# E2B snapshots the sandbox once the marker exists, so new sandboxes resume with both running.
#
#   1. As $DARLING_BOOT_USER (macbox): runtime/desktop's start-desktop.sh on $MACBOX_SCREEN_DISPLAY
#      (default :99). It starts Xvfb with MIT-SHM off (Darling's June-2026 debs render black
#      windows with it on) and, unless MACBOX_DESKTOP=bare, the Mac-style desktop (xfwm4 title
#      bars with traffic lights, picom, menu bar, dock). It runs first, before anything else can
#      start an X server on that display. `macbox --backend darling` uses this display through
#      MACBOX_DARLING_DISPLAY (set by the template).
#   2. /usr/local/bin/darling-boot (the Darling container, then the marker).
# A failed desktop start is logged to /tmp/macbox-sandbox-boot.log and does not stop step 2.
set -eu
TARGET=${DARLING_BOOT_USER:-macbox}
DISP=${MACBOX_SCREEN_DISPLAY:-:99}
LOG=/tmp/macbox-sandbox-boot.log
DESK=/usr/local/share/macbox/runtime/desktop/start-desktop.sh
if [ "$(id -un)" != "$TARGET" ]; then
  [ "$(id -u)" = 0 ] || { echo "macbox-sandbox-boot: not root and not $TARGET" >>"$LOG"; exit 1; }
  home=$(getent passwd "$TARGET" | cut -d: -f6)
  exec runuser -u "$TARGET" -- env HOME="$home" PATH=/usr/local/bin:/usr/bin:/bin \
    DARLING_BOOT_USER="$TARGET" MACBOX_SCREEN_DISPLAY="$DISP" \
    MACBOX_DESKTOP="${MACBOX_DESKTOP:-mac}" ${MACBOX_SCREEN:+MACBOX_SCREEN="$MACBOX_SCREEN"} \
    /usr/local/bin/macbox-sandbox-boot
fi
echo "macbox-sandbox-boot: $(id -un) display $DISP desktop ${MACBOX_DESKTOP:-mac}" >>"$LOG"
if [ -x "$DESK" ]; then
  if DISPLAY="$DISP" "$DESK" start </dev/null >>"$LOG" 2>&1; then
    echo "macbox-sandbox-boot: display ready" >>"$LOG"
  else
    echo "macbox-sandbox-boot: start-desktop.sh failed (exit $?)" >>"$LOG"
  fi
else
  echo "macbox-sandbox-boot: $DESK missing; no display started" >>"$LOG"
fi
exec /usr/local/bin/darling-boot
