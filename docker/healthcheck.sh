#!/usr/bin/env bash
# macbox-healthcheck - Docker HEALTHCHECK for the macbox sandbox image.
#
# The image is a general-purpose sandbox (default CMD: bash), so "healthy" means:
#   * the macbox binary starts (`macbox --version`), and
#   * if MACBOXD_HEALTH_URL is set, that URL answers with HTTP 2xx within 5 s.
#
# Set MACBOXD_HEALTH_URL only when the container runs macboxd. macboxd serves an unauthenticated
# liveness route GET /healthz and a readiness route GET /readyz (crates/macbox-server/src/api.rs)
# on its `listen` address (default 127.0.0.1:7700), for example
#   MACBOXD_HEALTH_URL=http://127.0.0.1:7700/healthz
#
# Exit 0 = healthy, 1 = unhealthy (Docker's contract).

set -uo pipefail

if ! timeout 5 macbox --version >/dev/null 2>&1; then
  echo "unhealthy: 'macbox --version' failed" >&2
  exit 1
fi

if [ -n "${MACBOXD_HEALTH_URL:-}" ]; then
  case "$MACBOXD_HEALTH_URL" in
    http://127.0.0.1:*|http://localhost:*|http://\[::1\]:*) ;;
    *) echo "unhealthy: MACBOXD_HEALTH_URL must be a loopback http:// URL" >&2; exit 1 ;;
  esac
  if ! curl -fsS --max-time 5 -o /dev/null "$MACBOXD_HEALTH_URL"; then
    echo "unhealthy: $MACBOXD_HEALTH_URL did not answer 2xx" >&2
    exit 1
  fi
fi
exit 0
