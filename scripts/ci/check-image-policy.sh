#!/usr/bin/env bash
# check-image-policy.sh - verify that a built macbox image is safe to publish and starts correctly.
#
#   scripts/ci/check-image-policy.sh <IMAGE>
#
# Fails (exit 1) when:
#   * the image carries an Apple-SDK marker (/opt/osxcross/CONTAINS_APPLE_SDK,
#     /opt/apple/CONTAINS_APPLE_SDK) or the label dev.macbox.contains-apple-sdk, or lacks
#     /opt/osxcross/NOT_BUILT (the public build never builds osxcross);
#   * any Apple artifact is found on the image filesystem: *.xip, *.ipsw, MacOSX*.sdk*,
#     iPhoneOS*.sdk*, iPhoneSimulator*.sdk*, *.xtoolsdk, darwin.artifactbundle,
#     Xcode*.app, *.mobileprovision (whole filesystem), or *.p12 / *.p8 signing secrets under
#     /opt, /home, /workspace, /usr/local/share/macbox, /var/lib/macbox{,d};
#   * `docker run IMAGE macbox --version` writes anything but the version line to STDOUT
#     (the entrypoint's capability report must go to stderr, or `macbox mcp` breaks);
#   * the HEALTHCHECK script, or `macboxd --help`, fails; or the image does not run as non-root.
#
# Needs: docker with the image available locally.

set -euo pipefail

die() { printf 'check-image-policy: FAIL: %s\n' "$*" >&2; exit 1; }
ok() { printf 'check-image-policy: ok   %s\n' "$*"; }

[ "$#" -eq 1 ] && [ -n "$1" ] || { echo "usage: $0 <IMAGE>" >&2; exit 2; }
IMAGE="$1"
command -v docker >/dev/null 2>&1 || die "docker is not installed"
docker image inspect "$IMAGE" >/dev/null 2>&1 || die "image not found locally: $IMAGE"

# 1. Labels.
label="$(docker image inspect -f '{{ index .Config.Labels "dev.macbox.contains-apple-sdk" }}' "$IMAGE")"
[ -z "$label" ] || [ "$label" = "<no value>" ] || die "image is labelled dev.macbox.contains-apple-sdk=$label"
ok "no Apple-SDK label"

# 2. Markers and filesystem scan (as root, bypassing the entrypoint, with a hard timeout).
# The script is expanded inside the container, not here.
# shellcheck disable=SC2016
scan='
set -eu
[ -e /opt/osxcross/NOT_BUILT ] || { echo "missing /opt/osxcross/NOT_BUILT"; exit 3; }
for m in /opt/osxcross/CONTAINS_APPLE_SDK /opt/apple/CONTAINS_APPLE_SDK; do
  [ ! -e "$m" ] || { echo "found marker $m"; exit 3; }
done
hits="$(find / -xdev \( -path /proc -o -path /sys -o -path /dev \) -prune -o \( \
  -iname "*.xip" -o -iname "*.ipsw" -o -name "MacOSX*.sdk*" -o -name "iPhoneOS*.sdk*" \
  -o -name "iPhoneSimulator*.sdk*" -o -name "*.xtoolsdk" -o -name "darwin.artifactbundle" \
  -o -name "Xcode*.app" -o -name "*.mobileprovision" \) -print 2>/dev/null | head -n 50)"
if [ -n "$hits" ]; then echo "Apple artifacts found:"; echo "$hits"; exit 3; fi
# Signing secrets: only where macbox and users put files (system packages may ship test keys).
secrets="$(find /opt /home /workspace /usr/local/share/macbox /var/lib/macbox /var/lib/macboxd \
  \( -name "*.p12" -o -name "*.p8" -o -name "*.mobileprovision" \) -print 2>/dev/null | head -n 50)"
if [ -n "$secrets" ]; then echo "signing secrets found:"; echo "$secrets"; exit 3; fi
'
if ! out="$(timeout 600 docker run --rm --user 0 --entrypoint /bin/sh "$IMAGE" -c "$scan" 2>&1)"; then
  die "filesystem policy: $out"
fi
ok "no Apple artifacts or markers on the filesystem"

# 3. Non-root default user.
user="$(docker image inspect -f '{{ .Config.User }}' "$IMAGE")"
case "$user" in
  ''|root|0|0:*) die "image runs as root (Config.User='$user')" ;;
esac
ok "runs as '$user'"

# 4. stdout cleanliness through the real entrypoint (report enabled).
stdout="$(timeout 120 docker run --rm "$IMAGE" macbox --version 2>/dev/null)" || die "'macbox --version' failed through the entrypoint"
lines="$(printf '%s\n' "$stdout" | grep -c . || true)"
[ "$lines" = 1 ] || die "entrypoint wrote to stdout (expected 1 line, got $lines): $stdout"
case "$stdout" in macbox\ *) ;; *) die "unexpected version output: $stdout" ;; esac
ok "entrypoint keeps stdout clean ($stdout)"

# 5. macboxd and the healthcheck.
timeout 60 docker run --rm -e MACBOX_ENTRYPOINT_QUIET=1 "$IMAGE" macboxd --help >/dev/null || die "'macboxd --help' failed"
ok "macboxd --help"
timeout 60 docker run --rm --entrypoint /usr/local/bin/macbox-healthcheck "$IMAGE" || die "healthcheck failed"
ok "healthcheck"

echo "check-image-policy: all checks passed for $IMAGE"
