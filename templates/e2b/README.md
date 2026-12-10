# macbox on E2B

```sh
npm i -g @e2b/cli && e2b auth login
MACBOX_IMAGE=ghcr.io/<owner>/<repo>:v0.1.0 templates/e2b/build.sh macbox
```

`build.sh` renders `e2b.Dockerfile` (`FROM $MACBOX_IMAGE`) and runs
`e2b template create macbox -d e2b.Dockerfile --cpu-count 8 --memory-mb 8192 --min-free-disk-mb 20480 -c <start> --ready-cmd <ready>`.

- **Start command:** `/usr/local/bin/macbox-entrypoint sleep infinity`, with `MACBOX_START_XVFB=1`
  set in the Dockerfile. E2B snapshots the running sandbox after the ready command passes, so
  Xvfb is already up (`DISPLAY=:99`) when a sandbox starts.
- **Ready command:** `test -S /tmp/.X11-unix/X99 && macbox --version`.
- **Format:** the current format is the Template SDK (`Template().fromImage()/fromDockerfile()`
  with `.setStartCmd()`, built with `Template.build(template, name, {cpuCount, memoryMB,
  minFreeDiskMb})`) or the CLI above. `e2b.toml` is legacy; `e2b template migrate` converts old
  `e2b.Dockerfile` + `e2b.toml` projects. This template uses the CLI.

## Limits (docs/research/sandbox-templates.md, "E2B limits", "E2B session/snapshot")

| | Hobby | Pro |
|---|---|---|
| vCPU / RAM | max 8 / 8 GiB | "8+" (contact support) |
| Free disk on top of the image | 10 GiB default, up to 25 GiB (`--min-free-disk-mb`) | 20 GiB default, up to 50 GiB |
| Continuous runtime | 1 h | 24 h (resets on pause/resume) |
| Template build | 1 h cap, RAM-backed `/tmp` about 3.9 GB | same |

Pause saves filesystem and memory; snapshots and forks capture memory too.

## vphone: does not fit

- E2B's public Firecracker guest-kernel configs (e2b-dev/fc-kernels, x86_64 6.1.158) have
  `# CONFIG_VHOST_VSOCK is not set`, `# CONFIG_VIRTUALIZATION is not set` and no module support,
  so there is no `/dev/vhost-vsock` and no `/dev/kvm` (an inference from that repo; the kernel
  production runs is not confirmed). vphoned is reachable only over vhost-vsock unless you build
  the unmerged `vsock-uds` QEMU branch.
- 8 GiB RAM is below vphone's 16 GB minimum (vphone-linux.md:59,63).

Use E2B for builds (`macbox build`, `macbox sign`) and Electron tests; drive iOS devices on a
dedicated host or a Mac through `macboxd` (docs/DEPLOY.md). To check a sandbox yourself, run `macbox-probe-vphone` (the image ships
`templates/probe-vphone.sh` under that name).

## Status

Not executed against E2B. The CLI flags come from the E2B CLI v2.26.1 reference cited above.
