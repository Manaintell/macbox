#!/usr/bin/env bash
# lint-shell.sh - syntax-check and shellcheck every shell script in the repository.
#
#   scripts/ci/lint-shell.sh [ROOT]
#
# Checks (ROOT defaults to the repository root):
#   * scripts/**/*.sh, docker/*.sh, hosts/*/scripts/*.sh, templates/**/*.sh
#   * `bash -n` (or `sh -n` for #!/bin/sh scripts) on each file
#   * `shellcheck -x -S warning` on each file (dialect from the shebang): warnings and errors
#     fail; info/style findings are not reported (run `shellcheck -x FILE` to see them)
#
# The shellcheck binary is required. Set ALLOW_NO_SHELLCHECK=1 to run only the syntax checks
# when it is not installed (local use only; CI always has it).
#
# Exit status: 0 when every file passes, 1 otherwise, 2 on usage errors.

set -euo pipefail

ROOT="${1:-$(cd "$(dirname "$0")/../.." && pwd -P)}"
[ -d "$ROOT" ] || { echo "lint-shell: no such directory: $ROOT" >&2; exit 2; }
cd "$ROOT"

files=()
while IFS= read -r -d '' f; do
  files+=("$f")
done < <(find scripts docker hosts templates -type f -name '*.sh' -not -path '*/.build/*' -print0 2>/dev/null | sort -z)

if [ "${#files[@]}" -eq 0 ]; then
  echo "lint-shell: no shell scripts found under $ROOT" >&2
  exit 1
fi

have_shellcheck=1
if ! command -v shellcheck >/dev/null 2>&1; then
  if [ "${ALLOW_NO_SHELLCHECK:-0}" = 1 ]; then
    echo "lint-shell: WARNING: shellcheck not installed; running syntax checks only" >&2
    have_shellcheck=0
  else
    echo "lint-shell: shellcheck is not installed (set ALLOW_NO_SHELLCHECK=1 to skip it locally)" >&2
    exit 1
  fi
fi

fail=0
for f in "${files[@]}"; do
  first="$(head -n 1 "$f")"
  case "$first" in
    '#!/bin/sh'*|'#!/usr/bin/env sh'*) dialect='sh'; checker=(sh -n) ;;
    *) dialect='bash'; checker=(bash -n) ;;
  esac
  if ! "${checker[@]}" "$f"; then
    echo "FAIL syntax ($dialect): $f" >&2
    fail=1
    continue
  fi
  if [ "$have_shellcheck" = 1 ]; then
    if ! shellcheck -x -S warning -s "$dialect" "$f"; then
      echo "FAIL shellcheck: $f" >&2
      fail=1
      continue
    fi
  fi
  echo "ok   $f"
done

exit "$fail"
