#!/usr/bin/env bash
# setup-sandbox.sh - one-time per sandbox: GUI tooling + Darling prefix + corecrypto fix.
# Assumes the macbox-darling E2B template (Ubuntu 24.04, Darling debs, xvfb, x11-utils,
# imagemagick, clang-18, lld). Installs xdotool (the only extra package) if missing.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
if ! command -v xdotool >/dev/null; then
  sudo apt-get update -qq >/dev/null
  sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq xdotool >/dev/null
fi
# First `darling shell` creates ~/.darling ("Setting up a new Darling prefix", ~2 s).
# Redirect ALL fds: when no container runs, darling forks darlingserver without dup2/setsid,
# so the daemon keeps the caller's stdout/stderr (a pipe would never see EOF).
timeout 120 darling shell true </dev/null >/dev/null 2>&1
"$HERE/darling-fix-corecrypto.sh" </dev/null
echo "setup ok: $(darling shell sw_vers -productVersion </dev/null 2>/dev/null) xdotool=$(dpkg-query -W -f='${Version}' xdotool)"
