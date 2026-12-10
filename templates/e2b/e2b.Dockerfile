# E2B template for macbox. build.sh renders MACBOX_IMAGE into the FROM line (E2B's builder pulls
# it from a registry, so it must be a pullable reference, e.g. ghcr.io/<owner>/<repo>:<version>).
# The base image needs /etc/os-release (Debian/Ubuntu, ...): the macbox image is Ubuntu 24.04.
# Do NOT point this at a private image containing Apple's SDK unless the E2B team/registry is
# private to your organisation.
FROM __MACBOX_IMAGE__

# Headless display for Electron / Chromium tests started inside the sandbox.
ENV MACBOX_START_XVFB=1 \
    DISPLAY=:99
WORKDIR /workspace
