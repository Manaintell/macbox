#!/usr/bin/env bash
# darling-preinit.sh - create the Darling prefix (~/.darling) of the current user at image build
# time, apply macbox's corecrypto fix to it, and stop the container again.
#
# Run as the image user (macbox) from docker/Dockerfile. Creating a prefix mounts an overlay and
# enters new namespaces through the setuid /usr/bin/darling, which needs privileges a plain
# `docker build` RUN step usually does not have. So:
#
#   DARLING_PREINIT=auto (default)  try; on failure remove the partial prefix, record "deferred"
#                                   and exit 0. The pipe-safe shim (/usr/local/bin/darling)
#                                   creates the prefix on first use instead (about 4 s).
#   DARLING_PREINIT=1               failure fails the build (the E2B build asserts this).
#   DARLING_PREINIT=0               skip.
#
# The result is written to /etc/macbox-darling (key=value), which the entrypoint report prints.
set -uo pipefail

MODE="${DARLING_PREINIT:-auto}"
STATUS_FILE=/etc/macbox-darling
PREFIX="${DPREFIX:-$HOME/.darling}"
FIX=/usr/local/share/macbox/runtime/gui/darling-fix-corecrypto.sh
LOG="$(mktemp)"

record() { printf '%s\n' "$@" | sudo tee -a "$STATUS_FILE" >/dev/null; }
log() { printf 'darling-preinit: %s\n' "$*"; }

if [ ! -x /usr/bin/darling ]; then
  log "Darling is not installed on $(uname -m); nothing to do"
  record "prefix=none"
  exit 0
fi
if [ "$MODE" = 0 ]; then
  log "DARLING_PREINIT=0: skipped"
  record "prefix=deferred (skipped at build time)"
  exit 0
fi

fail() {
  log "FAILED: $*"
  tail -n 30 "$LOG" || true
  timeout 60 /usr/bin/darling shutdown </dev/null >/dev/null 2>&1 || true
  if [ "$MODE" = 1 ]; then exit 1; fi
  log "continuing without a prebuilt prefix (DARLING_PREINIT=auto); it is created on first use"
  sudo rm -rf "$PREFIX"
  record "prefix=deferred (build step could not create it: $*)"
  exit 0
}

start=$(date +%s)
timeout 300 darling shell true </dev/null >"$LOG" 2>&1 || fail "darling shell true"
log "prefix created at $PREFIX in $(( $(date +%s) - start )) s"
ver="$(timeout 60 darling shell sw_vers -productVersion </dev/null 2>>"$LOG")" || fail "darling shell sw_vers"
log "macOS (Darling) $ver"
if [ -x "$FIX" ]; then
  "$FIX" </dev/null >>"$LOG" 2>&1 || fail "darling-fix-corecrypto.sh"
  log "corecrypto fix applied"
fi
timeout 60 /usr/bin/darling shutdown </dev/null >>"$LOG" 2>&1 || true
for _ in $(seq 1 20); do
  pgrep -u "$(id -u)" -f '^darlingserver' >/dev/null 2>&1 || break
  sleep 0.5
done
pgrep -u "$(id -u)" -f '^darlingserver' >/dev/null 2>&1 && fail "darlingserver still running after shutdown"
[ -d "$PREFIX/usr" ] || fail "$PREFIX/usr missing after init"
rm -f "$LOG" /tmp/darling-boot-*.log /tmp/darling-boot-*.lock
record "prefix=prebuilt ($PREFIX, macOS $ver, $(du -sh "$PREFIX" 2>/dev/null | cut -f1))"
log "done"
