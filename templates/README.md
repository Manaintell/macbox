# Sandbox templates

Templates that run the ONE macbox image (`docker/Dockerfile`: macbox CLI/MCP, Darling with the
pipe-safe shim and a prebuilt prefix, Xvfb/xdotool/ImageMagick, clang-18/lld with mac-cc and
mac-bundle, xtool, rcodesign, Node) on hosted agent sandboxes. Per-platform install steps:
[docs/INSTALL.md](../docs/INSTALL.md).

- **E2B** builds `docker/Dockerfile` directly with E2B's remote builder
  (`Template().fromDockerfile()`, no registry needed) and is **verified end to end**
  (build, CLI, doctor, mac-cc compile, Darling boot/install/launch/screenshot/shutdown).
- The other providers start `FROM` the published image (`ghcr.io/<owner>/<repo>`, released by
  `.github/workflows/release.yml`) or build the Dockerfile with the provider's builder. They are
  written from the provider docs and **have not been run** (no accounts).
- `e2b-darling/` is the earlier Darling-only E2B template; its `files/darling` shim and
  `files/darling-boot` are reused by `docker/Dockerfile`.

Darling is x86_64-only and needs to mount an overlay and create namespaces. That works in E2B's
Firecracker VMs; in container sandboxes it may need a privileged container or a VM runtime.

None of the templates contain Apple software. Bring the darwin SDK yourself at run time
(`docker/README.md` "Apple software"), or build a private derived image
(`docker/Dockerfile.private`, `docker/Dockerfile.osxcross`) and push it to a **private** registry.

| Provider | Template | Max resources (research) | Arch | Darling | vphone (iOS VM) fits? |
|---|---|---|---|---|---|
| [E2B](e2b/) | `build.mjs` (`fromDockerfile(docker/Dockerfile)`), `verify.mjs`; aliases `macbox` (2 vCPU / 4 GB), `macbox-6g` (4 vCPU / 6 GB) | 8 vCPU / 8 GiB (Hobby), "8+" Pro; +25/50 GiB free disk | amd64 | **verified** | **No**: public guest kernels have no `CONFIG_VHOST_VSOCK`/`CONFIG_VIRTUALIZATION`; RAM below 16 GB |
| [Daytona](daytona/) | `Dockerfile` + `create-snapshot.sh` | 4 vCPU / 8 GB / 10 GB disk (org max, raisable via support) | amd64 only | unverified | **No** at default limits |
| [Modal](modal/) | `app.py` (`Image.from_registry` / `from_dockerfile`, `Sandbox.create`) | 64 cores / 336 GiB, 512 GiB disk | amd64 (arm64 beta) | unverified (use `runtime="vm"`) | **Unproven**: best candidate (`runtime="vm"`); gVisor runtime has no vsock |
| [Cloudflare](cloudflare/) | `Dockerfile` + `wrangler.jsonc` + Worker | 4 vCPU / 12 GiB / 20 GB disk (`standard-4`) | amd64 only | unverified | **No** at default limits |
| [Vercel](vercel/) | notes only (`vercel vcr build`) | 8 vCPU / 16 GB (Pro), 32 / 64 GB (Ent.), 64 GB disk | amd64 (arm64 option) | unverified | **Unproven**: vhost-vsock undocumented |

Sources for the resource numbers: `docs/research/sandbox-templates.md` (Facts section, with links
to the provider docs it read). Provider CLIs and SDKs change often.

## vphone in sandboxes

vphone-linux needs `/dev/vhost-vsock` (or the unmerged `vsock-uds` QEMU branch), 8+ CPUs,
16-32 GB RAM, `/dev/shm` at least the guest RAM, `vm.max_map_count >= 1048576` and about 100 GB
free to create the VM (docs/research/vphone-linux.md:23,59,63). `/dev/kvm` does not help: the
vphone KVM path needs Apple Silicon running a patched kernel (vphone-linux.md:61).

Before trying vphone on any provider, run the probe inside a fresh sandbox:

```sh
bash templates/probe-vphone.sh          # or: --json
```

Until a probe passes, the supported setup is "vphone on a dedicated Linux host (>= 16 vCPU,
32 GB, vhost_vsock)" with sandboxes used for builds and orchestration only (docs/DEPLOY.md).

## Runtime notes common to all templates

- The image entrypoint prints a capability report to **stderr** and then runs the command.
  Providers that ignore `ENTRYPOINT`/`CMD` (Vercel, and commands run through provider `exec`
  APIs) skip it; run `macbox doctor` yourself.
- Darling: call `darling` (the shim in `/usr/local/bin`), never `/usr/bin/darling` directly; the
  shim boots the container detached from your pipes. `MACBOX_BOOT_DARLING=1` on the container
  start makes the entrypoint boot it up front. `/etc/macbox-darling` records the Darling version
  and whether the prefix was prebuilt.
- For headless Electron tests, either set `MACBOX_START_XVFB=1` on the container start command
  (Xvfb on `:99`), or wrap the command: `xvfb-run -a npx playwright test`.
- The default user is `macbox` (uid 1000, passwordless sudo), working directory `/workspace`.
