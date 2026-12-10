# Daytona snapshot for macbox (container sandboxes). create-snapshot.sh renders MACBOX_IMAGE
# into the FROM line. Daytona images must be linux/amd64 (docs/research/sandbox-templates.md,
# "Daytona format").
FROM __MACBOX_IMAGE__

ENV MACBOX_START_XVFB=1 \
    DISPLAY=:99
WORKDIR /workspace
