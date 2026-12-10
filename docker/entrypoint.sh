#!/usr/bin/env bash
# macbox-entrypoint - container entrypoint for the macbox sandbox image.
#
# Runs under tini (PID 1). It:
#   1. optionally starts Xvfb (MACBOX_START_XVFB=1) for headless Electron / Chromium testing;
#   2. prints a capability report (image features, `macbox doctor`, device nodes, resources) to
#      STDERR. stdout is never written, so `docker run ... macbox mcp` keeps a clean JSON-RPC
#      stream;
#   3. exec "$@" (default CMD: bash).
#
# Environment:
#   MACBOX_ENTRYPOINT_QUIET=1   skip the report (step 2). Recommended for latency-sensitive
#                               starts (e.g. one sandbox per MCP request).
#   MACBOX_DOCTOR_TIMEOUT=SECS  bound on `macbox doctor` (default 15). The report never fails the
#                               container: a missing SDK is normal in the public image.
#   MACBOX_START_XVFB=1         start `Xvfb $DISPLAY` (DISPLAY defaults to :99) in the background
#                               and export DISPLAY for the command.
#   MACBOX_XVFB_SCREEN=WxHxD    Xvfb screen geometry (default 1920x1080x24).
#   MACBOX_BOOT_DARLING=1       boot this user's Darling container (through the pipe-safe shim
#                               /usr/local/bin/darling, stdio on a log file) before the command,
#                               so the first `darling shell` / `macbox --backend darling` call
#                               is warm. Needs a privileged container under Docker.
#
# Exit status: that of "$@" (this script execs it). With no arguments it execs bash.

set -uo pipefail

log() { printf '%s\n' "$*" >&2; }

start_xvfb() {
  [ "${MACBOX_START_XVFB:-0}" = 1 ] || return 0
  if ! command -v Xvfb >/dev/null 2>&1; then
    log "macbox-entrypoint: MACBOX_START_XVFB=1 but Xvfb is not installed (image built with WITH_ELECTRON=0?)"
    return 0
  fi
  export DISPLAY="${DISPLAY:-:99}"
  local screen="${MACBOX_XVFB_SCREEN:-1920x1080x24}"
  case "$screen" in
    [0-9]*x[0-9]*x[0-9]*) ;;
    *) log "macbox-entrypoint: invalid MACBOX_XVFB_SCREEN '$screen'; using 1920x1080x24"; screen=1920x1080x24 ;;
  esac
  # -nolisten tcp: local clients only. The process is reparented to tini when we exec.
  Xvfb "$DISPLAY" -screen 0 "$screen" -nolisten tcp >/dev/null 2>&1 &
  local pid=$!
  # Wait up to ~5 s for the X socket (display [host]:N[.screen] -> /tmp/.X11-unix/XN).
  local num="${DISPLAY#*:}"
  num="${num%%.*}"
  local sock="/tmp/.X11-unix/X${num}"
  for _ in $(seq 1 50); do
    [ -S "$sock" ] && break
    kill -0 "$pid" 2>/dev/null || { log "macbox-entrypoint: Xvfb exited early"; return 0; }
    sleep 0.1
  done
  if [ -S "$sock" ]; then
    log "macbox-entrypoint: Xvfb running on DISPLAY=$DISPLAY (pid $pid, $screen)"
  else
    log "macbox-entrypoint: Xvfb did not create $sock within 5 s"
  fi
}

boot_darling() {
  [ "${MACBOX_BOOT_DARLING:-0}" = 1 ] || return 0
  if [ ! -x /usr/bin/darling ]; then
    log "macbox-entrypoint: MACBOX_BOOT_DARLING=1 but Darling is not installed ($(uname -m))"
    return 0
  fi
  local t0 t1
  t0=$(date +%s)
  if DARLING_BOOT_USER="$(id -un)" DARLING_BOOT_LOG="/tmp/darling-boot-entrypoint.log" \
      timeout 300 /usr/local/bin/darling-boot </dev/null >/dev/null 2>&1; then
    t1=$(date +%s)
    log "macbox-entrypoint: Darling container up for $(id -un) in $((t1 - t0)) s"
  else
    log "macbox-entrypoint: Darling did not boot (unprivileged container?); see /tmp/darling-boot-entrypoint.log"
  fi
}

yesno() { if "$@" >/dev/null 2>&1; then echo yes; else echo no; fi; }

report() {
  [ "${MACBOX_ENTRYPOINT_QUIET:-0}" = 1 ] && return 0
  local to="${MACBOX_DOCTOR_TIMEOUT:-15}"
  case "$to" in ''|*[!0-9]*) to=15 ;; esac

  log "==== macbox sandbox capabilities (stderr; MACBOX_ENTRYPOINT_QUIET=1 to skip) ===="
  if [ -r /etc/macbox-image-features ]; then
    log "image features: $(tr '\n' ' ' </etc/macbox-image-features)"
  fi
  log "arch: $(uname -m)  cpus: $(nproc 2>/dev/null || echo '?')  mem: $(awk '/MemTotal/ { printf "%d MiB", $2/1024 }' /proc/meminfo 2>/dev/null || echo '?')"
  log "macbox: $(macbox --version 2>/dev/null || echo missing)   macboxd: $(command -v macboxd >/dev/null 2>&1 && echo present || echo missing)"
  log "node: $(node --version 2>/dev/null || echo missing)   Xvfb: $(yesno command -v Xvfb)   DISPLAY: ${DISPLAY:-unset}"
  if [ -r /etc/macbox-darling ]; then
    log "darling: $(tr '\n' ';' </etc/macbox-darling)  container running: $(yesno pgrep -u "$(id -u)" -f '^darlingserver')"
  fi
  log "mac-cc: $(yesno command -v mac-cc)   clang-18: $(yesno command -v clang-18)   ld64.lld: $(yesno command -v ld64.lld)   xdotool: $(yesno command -v xdotool)   import: $(yesno command -v import)"
  if [ -e /opt/osxcross/CONTAINS_APPLE_SDK ]; then
    log "osxcross: built (PRIVATE image: contains Apple's SDK, do not publish)"
  else
    log "osxcross: not built (public image; see docker/README.md)"
  fi
  log "/dev/kvm: $(yesno test -e /dev/kvm)   /dev/vhost-vsock rw: $(yesno test -r /dev/vhost-vsock -a -w /dev/vhost-vsock)   /dev/shm free: $(df -Pm /dev/shm 2>/dev/null | awk 'NR==2 { print $4 " MiB" }')"
  log "vm.max_map_count: $(cat /proc/sys/vm/max_map_count 2>/dev/null || echo '?') (vphone needs >= 1048576)"
  if command -v macbox >/dev/null 2>&1; then
    log "---- macbox doctor (timeout ${to}s) ----"
    # doctor exits non-zero when anything is missing (normal without an SDK); never fatal here.
    timeout --kill-after=2 "$to" macbox doctor </dev/null 1>&2 || log "(macbox doctor reported missing pieces or timed out; this is informational)"
  fi
  log "==== end of capabilities ===="
}

start_xvfb
boot_darling
report

if [ "$#" -eq 0 ]; then
  set -- bash
fi
exec "$@"
