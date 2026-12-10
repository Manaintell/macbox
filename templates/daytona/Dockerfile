# Daytona snapshot for macbox (container sandboxes). create-snapshot.sh renders MACBOX_IMAGE
# into the FROM line: the published image built from docker/Dockerfile (the one production
# image: macbox, Darling, Xvfb, clang-18/lld, mac-cc, xtool, rcodesign, Node). Daytona images must
# be linux/amd64 (docs/research/sandbox-templates.md, "Daytona format"); Darling is amd64-only.
#
# UNVERIFIED: not built or run on Daytona by the macbox authors. Darling needs to mount an
# overlay and create namespaces; whether Daytona container sandboxes allow that is unknown
# (Linux VM sandboxes are the better bet). MACBOX_BOOT_DARLING=1 makes the entrypoint try to boot
# the Darling container at start; failure is logged to stderr and is not fatal.
FROM __MACBOX_IMAGE__

ENV MACBOX_START_XVFB=1 \
    MACBOX_BOOT_DARLING=1 \
    DISPLAY=:99
WORKDIR /workspace
