# Sandbox templates

Ready-to-adapt templates that run the public macbox image (`docker/Dockerfile`, published by
`.github/workflows/release.yml` to `ghcr.io/<owner>/<repo>`) on hosted agent sandboxes.

Every template starts **FROM the published image** instead of rebuilding it from source: the
full build compiles Rust, rcodesign and pulls Swift, which is too slow for provider builders
(E2B, for example, caps template builds at 1 hour with a RAM-backed `/tmp` of about 3.9 GB:
docs/research/sandbox-templates.md "E2B limits").

None of the templates contain Apple software. Bring the darwin SDK yourself at run time
(`docker/README.md` "Apple software"), or build a private derived image
(`docker/Dockerfile.private`) and push it to a **private** registry the provider can pull from.

| Provider | Template | Max resources (research) | Arch | vphone (iOS VM) fits? |
|---|---|---|---|---|
| [E2B](e2b/) | `e2b.Dockerfile` + `build.sh` (`e2b template create`) | 8 vCPU / 8 GiB (Hobby), "8+" Pro; +25/50 GiB free disk | amd64 | **No**: public guest kernels have no `CONFIG_VHOST_VSOCK`/`CONFIG_VIRTUALIZATION`; RAM below 16 GB |
| [Daytona](daytona/) | `Dockerfile` + `create-snapshot.sh` | 4 vCPU / 8 GB / 10 GB disk (org max, raisable via support) | amd64 only | **No** at default limits |
| [Modal](modal/) | `app.py` (`Image.from_registry` / `from_dockerfile`, `Sandbox.create`) | 64 cores / 336 GiB, 512 GiB disk | amd64 (arm64 beta) | **Unproven**: best candidate (`runtime="vm"`); gVisor runtime has no vsock |
| [Cloudflare](cloudflare/) | `Dockerfile` + `wrangler.jsonc` + Worker | 4 vCPU / 12 GiB / 20 GB disk (`standard-4`) | amd64 only | **No** at default limits |
| [Vercel](vercel/) | notes only (`vercel vcr build`) | 8 vCPU / 16 GB (Pro), 32 / 64 GB (Ent.), 64 GB disk | amd64 (arm64 option) | **Unproven**: vhost-vsock undocumented |

Sources for every number: `docs/research/sandbox-templates.md` (Facts section, with links to the
provider docs it read). Provider CLIs and SDKs change often; the commands here **have not been
run against the providers** (see each README).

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
- For headless Electron tests, either set `MACBOX_START_XVFB=1` on the container start command
  (Xvfb on `:99`), or wrap the command: `xvfb-run -a npx playwright test`.
- The default user is `macbox` (uid 1000, passwordless sudo), working directory `/workspace`.
