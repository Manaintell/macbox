# macbox on Modal

```sh
pip install modal && modal setup
MACBOX_IMAGE=ghcr.io/<owner>/<repo>:v0.1.0 python templates/modal/app.py -- macbox doctor
```

`app.py` looks up (or creates) the Modal app `macbox`, builds the image with
`modal.Image.from_registry($MACBOX_IMAGE)` (or `modal.Image.from_dockerfile("docker/Dockerfile",
context_dir=<repo>)` with `--from-source`), creates a sandbox with
`modal.Sandbox.create(app=..., image=..., runtime=..., cpu=(req, limit), memory=(req, limit),
timeout=...)`, runs the command and terminates the sandbox. Defaults: 4 cores (8 vCPU), 16 GiB,
1 h, `runtime="gvisor"`.

Apple SDK: mount it from a `modal.Volume` at `/home/macbox/.swiftpm/swift-sdks` (or install a
`darwin.xtoolsdk` from a Volume with `xtool sdk install`), never bake it into an image Modal
could share.

## Darling (macOS userland): unverified

The image includes Darling (amd64 only), used by `mac-cc` output and `macbox --backend darling`.
Darling mounts an overlay and creates namespaces through its setuid launcher; Modal's default
gVisor runtime most likely refuses that, so pass `--runtime vm`:

```sh
MACBOX_IMAGE=... python templates/modal/app.py --runtime vm -- bash -lc \
  'cat /etc/macbox-darling && darling shell sw_vers && macbox --backend darling boot && macbox --backend darling shutdown'
```

`--from-source` builds `docker/Dockerfile` (single-stage) on Modal; the Darling prefix is then
created on first use if Modal's builder cannot create it.

## Limits (docs/research/sandbox-templates.md, "Modal limits", "Modal kvm/snapshot")

| | Value |
|---|---|
| CPU-only sandbox max | 64 physical cores (128 vCPU), 336 GiB RAM |
| Default request | 0.125 core / 128 MiB (bursting) - always set explicit values |
| Disk | VM runtime root filesystem fixed 512 GiB; per-container quota 512 GiB |
| Timeout | 5 min default, 24 h max |
| Runtimes | gVisor (default) and VM (microVM, own kernel, KVM-isolated) |
| Nested virtualization | select Enterprise customers only (`experimental_options={"enable_nested_virt": True}`) |
| Memory snapshots | alpha: expire after 7 days, terminate the sandbox when taken, same instance type to restore; filesystem snapshots 30-day TTL |
| Platform | linux/amd64 default; linux/arm64 VM sandboxes in public beta (no memory snapshots) |

## vphone: unproven, best candidate

Modal is the first place to try vphone (docs/research/sandbox-templates.md "Recommendation"):
it has the CPU, RAM and disk headroom. But:

- **gVisor runtime: no.** gVisor's source has no vsock socket type and no vhost or KVM device,
  so `/dev/vhost-vsock` cannot exist there.
- **VM runtime: unknown.** Modal does not document `/dev/vhost-vsock` or a loadable
  `vhost_vsock` module. Probe it:

  ```sh
  MACBOX_IMAGE=... python templates/modal/app.py --runtime vm --cpu 8 --memory-mib 32768 \
      -- macbox-probe-vphone --json
  ```

  If the probe passes, try a TCG boot with SMP=8, MEM=6G (`scripts/vphone-setup.sh`). Without
  vhost-vsock the only route is the unmerged `vsock-uds` QEMU branch.
- Nested KVM does not help vphone on x86 (its KVM path needs Apple Silicon).

## Status

Not executed against Modal (no account); Darling on Modal is unverified. The image is the one
verified on E2B (templates/e2b/README.md). `app.py` is syntax-checked only (`python3 -m py_compile`).
