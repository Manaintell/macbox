# syntax=docker/dockerfile:1.7
#
# Cloudflare Sandbox SDK container for macbox.
#
# Wrangler builds this file (`image: "./Dockerfile"` in wrangler.jsonc) with your local Docker
# and pushes it to Cloudflare's registry on `wrangler deploy`. Containers must be linux/amd64.
#
# "Using arbitrary base images" (https://developers.cloudflare.com/sandbox/sdk/configuration/
# dockerfile/, read 2026-12-10, SDK 0.12.14): copy the standalone `sandbox` binary from the
# official image and make it the ENTRYPOINT; it serves the HTTP API the SDK talks to and runs
# CMD as a child with signal forwarding. Always match the image tag to the npm package version
# of @cloudflare/sandbox in package.json.
#
# NOTE: docs/research/sandbox-templates.md describes the 1.0 preview line instead
# (`COPY --from=docker.io/cloudflare/sandbox:<VERSION> /usr/local/bin/sandbox-shim ...`). If you
# move package.json to @cloudflare/sandbox@next, switch this COPY to the 1.0 form and follow the
# migration guide. Never mix the two lines.
#
# MACBOX_IMAGE: the published linux/amd64 macbox image (docker/Dockerfile: macbox, Darling, Xvfb,
# clang-18/lld, mac-cc, xtool, rcodesign, Node). The default is the local tag produced by
# `docker buildx build -f docker/Dockerfile -t macbox-sandbox .` (docker/README.md).
ARG MACBOX_IMAGE=macbox-sandbox:latest
ARG CLOUDFLARE_SANDBOX_VERSION=0.12.14

FROM docker.io/cloudflare/sandbox:${CLOUDFLARE_SANDBOX_VERSION} AS cfsandbox

FROM ${MACBOX_IMAGE}
COPY --from=cfsandbox /container-server/sandbox /sandbox

ENV DISPLAY=:99
# The sandbox binary runs CMD as a child: our entrypoint prints the capability report (stderr),
# starts Xvfb, tries to boot the Darling container (MACBOX_BOOT_DARLING=1; UNVERIFIED on
# Cloudflare: Darling needs overlay mounts and namespaces inside the container), then idles.
# Commands from the SDK run through the sandbox API, not this CMD.
ENV MACBOX_START_XVFB=1 \
    MACBOX_BOOT_DARLING=1
ENTRYPOINT ["/sandbox"]
CMD ["/usr/local/bin/macbox-entrypoint", "sleep", "infinity"]
