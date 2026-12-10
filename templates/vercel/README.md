# macbox on Vercel Sandbox (notes)

Vercel Sandbox runs custom OCI images pushed to the Vercel Container Registry (VCR). There is no
template file to maintain: push the published macbox image (or build `docker/Dockerfile`) to VCR
and pass it to `Sandbox.create({ image })`.

```sh
# from the repository root; linux/amd64 is the default, --platform linux/arm64 is available
vercel vcr build docker . macbox:v0.1.0 --push
```

(`vercel vcr build docker . repo:tag --push`, docs/research/sandbox-templates.md "Vercel
format". The command builds `./Dockerfile` by default; check `vercel vcr build --help` for the
option that selects `docker/Dockerfile`, or retag and push the published image instead. Not
executed by the macbox authors.)

**Vercel ignores `ENTRYPOINT` and `CMD`.** Start processes with `runCommand()`. So the macbox
entrypoint (capability report, `MACBOX_START_XVFB`) does not run: call
`macbox doctor` yourself, and start Xvfb (`Xvfb :99 -nolisten tcp &` and `DISPLAY=:99`) or use
`xvfb-run -a` for Electron tests.

## Darling (macOS userland): unverified

The image includes Darling (amd64 only). Vercel ignores `ENTRYPOINT`, so the container is not
booted for you: the first `darling ...` or `macbox --backend darling boot` call boots it through
the pipe-safe shim (`/usr/local/bin/darling`), or run `darling-boot` once
(`DARLING_BOOT_USER` defaults to `macbox` in the image). Vercel sandboxes are Firecracker
microVMs with sudo, like E2B where Darling works, but this has not been tried on Vercel. Without
a prebuilt prefix (`/etc/macbox-darling` says `prefix=deferred`), the first call takes about 4 s
longer.

## Limits (docs/research/sandbox-templates.md, "Vercel format", "Vercel limits", "Vercel snapshot")

| | Hobby | Pro | Enterprise |
|---|---|---|---|
| vCPU / memory | 4 / 8 GB | 8 / 16 GB | 32 / 64 GB (2 GB per vCPU) |
| Disk | fixed 64 GB ephemeral NVMe | same | same |
| Session | 45 min | 24 h | 24 h (resets on stop/resume) |

- Image limits: 2 GB per compressed layer, 15 GB total compressed, 2,000,000 filesystem entries.
  The macbox image's largest layers (Swift base, Rust toolchain) must stay under 2 GB
  compressed each; build with `WITH_VPHONE=0`.
- Isolation: Firecracker microVM; sudo, Docker and FUSE allowed.
- Snapshots: filesystem only (automatic on stop for persistent sandboxes, or `snapshot()`),
  30-day expiry after last use by default; no memory snapshots.

## vphone: unproven

Pro/Enterprise have enough CPU and RAM (8+ vCPU, 16+ GB), but the disk is a fixed 64 GB (vphone
asks for about 100 GB free to create a VM; a finished VM is about 16 GB plus the qcow2 overlay),
and Vercel does not document `/dev/vhost-vsock`. Probe a Pro or Enterprise sandbox with
`macbox-probe-vphone` before planning on it (second in the research's probe order, after Modal's
VM runtime).

## Status

Not executed against Vercel (no account). The image is the one verified on E2B
(templates/e2b/README.md).
