#!/usr/bin/env bash
# build.sh - create the macbox E2B template with the E2B CLI.
#
#   MACBOX_IMAGE=ghcr.io/<owner>/<repo>:<version> templates/e2b/build.sh [TEMPLATE_NAME]
#
# Environment (defaults fit the Hobby tier maximum: docs/research/sandbox-templates.md):
#   MACBOX_IMAGE        required: pullable image reference to start FROM
#   E2B_CPU_COUNT       default 8     (Hobby max 8 vCPU)
#   E2B_MEMORY_MB       default 8192  (Hobby max 8 GiB)
#   E2B_MIN_FREE_DISK_MB default 20480 (Hobby max 25 GiB, Pro 50 GiB)
#
# Uses the CLI form documented for e2b CLI v2.26.1:
#   e2b template create <name> -d <Dockerfile> --cpu-count N --memory-mb M \
#     --min-free-disk-mb D -c <start-cmd> --ready-cmd <cmd>
# (https://docs.e2b.dev/sdk-reference/cli/v2.26.1/template.md). e2b.toml is the legacy format;
# this script does not write one. NOT executed against E2B by the macbox authors.

set -euo pipefail

die() { printf 'e2b/build.sh: %s\n' "$*" >&2; exit 1; }

NAME="${1:-macbox}"
case "$NAME" in ''|*[!a-z0-9_-]*) die "template name must match [a-z0-9_-]+ (got '$NAME')" ;; esac
[ -n "${MACBOX_IMAGE:-}" ] || die "set MACBOX_IMAGE to the published macbox image (e.g. ghcr.io/<owner>/<repo>:v0.1.0)"
case "$MACBOX_IMAGE" in *[[:space:]]*|*'|'*|*'&'*) die "invalid MACBOX_IMAGE" ;; esac
command -v e2b >/dev/null 2>&1 || die "the e2b CLI is not installed (npm i -g @e2b/cli)"

CPU="${E2B_CPU_COUNT:-8}"
MEM="${E2B_MEMORY_MB:-8192}"
DISK="${E2B_MIN_FREE_DISK_MB:-20480}"
for v in "$CPU" "$MEM" "$DISK"; do case "$v" in ''|*[!0-9]*) die "resource values must be integers" ;; esac; done

HERE="$(cd "$(dirname "$0")" && pwd -P)"
work="$(mktemp -d "${TMPDIR:-/tmp}/macbox-e2b.XXXXXX")"
trap 'rm -rf "$work"' EXIT
sed "s|__MACBOX_IMAGE__|${MACBOX_IMAGE}|" "$HERE/e2b.Dockerfile" > "$work/e2b.Dockerfile"

# Start command: the image entrypoint (capability report on stderr, Xvfb on :99) then an idle
# process; agents run `macbox ...` through the E2B commands API. Ready when Xvfb's socket exists
# and macbox runs.
START='/usr/local/bin/macbox-entrypoint sleep infinity'
READY='test -S /tmp/.X11-unix/X99 && macbox --version'

cd "$work"
e2b template create "$NAME" -d e2b.Dockerfile \
  --cpu-count "$CPU" --memory-mb "$MEM" --min-free-disk-mb "$DISK" \
  -c "$START" --ready-cmd "$READY"
