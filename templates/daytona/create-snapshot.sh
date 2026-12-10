#!/usr/bin/env bash
# create-snapshot.sh - create a Daytona snapshot that runs the macbox image.
#
#   MACBOX_IMAGE=ghcr.io/<owner>/<repo>:<version> templates/daytona/create-snapshot.sh [NAME]
#
# Container snapshots can be built from a Dockerfile:
#   <daytona CLI> snapshot create NAME --dockerfile ./Dockerfile
# (https://www.daytona.io/docs/en/snapshots.md; the docs page shows the CLI as `daytona-v0`).
# Linux VM sandboxes (sandbox_class=LINUX_VM) cannot be built from a Dockerfile: push the image
# to a registry and create the snapshot from the image reference in the Daytona dashboard/SDK
# (https://www.daytona.io/docs/en/linux-sandboxes.md).
#
# Environment:
#   MACBOX_IMAGE   required: pullable linux/amd64 image reference
#   DAYTONA_CLI    CLI executable (default: daytona)
#
# NOT executed against Daytona by the macbox authors.

set -euo pipefail

die() { printf 'daytona/create-snapshot.sh: %s\n' "$*" >&2; exit 1; }

NAME="${1:-macbox}"
case "$NAME" in ''|*[!A-Za-z0-9_.-]*) die "invalid snapshot name '$NAME'" ;; esac
[ -n "${MACBOX_IMAGE:-}" ] || die "set MACBOX_IMAGE to the published macbox image (linux/amd64)"
case "$MACBOX_IMAGE" in *[[:space:]]*|*'|'*|*'&'*) die "invalid MACBOX_IMAGE" ;; esac
CLI="${DAYTONA_CLI:-daytona}"
command -v "$CLI" >/dev/null 2>&1 || die "Daytona CLI '$CLI' not found (set DAYTONA_CLI)"

HERE="$(cd "$(dirname "$0")" && pwd -P)"
work="$(mktemp -d "${TMPDIR:-/tmp}/macbox-daytona.XXXXXX")"
trap 'rm -rf "$work"' EXIT
sed "s|__MACBOX_IMAGE__|${MACBOX_IMAGE}|" "$HERE/Dockerfile" > "$work/Dockerfile"

cd "$work"
"$CLI" snapshot create "$NAME" --dockerfile ./Dockerfile
