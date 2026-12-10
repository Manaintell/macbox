# macbox on Daytona

```sh
MACBOX_IMAGE=ghcr.io/<owner>/<repo>:v0.1.0 templates/daytona/create-snapshot.sh macbox
```

The script renders `Dockerfile` (`FROM $MACBOX_IMAGE`) and runs
`daytona snapshot create macbox --dockerfile ./Dockerfile` (the Daytona docs print the CLI as
`daytona-v0`; set `DAYTONA_CLI` accordingly). With the SDK, the equivalent is
`Image.from_dockerfile(...)`. Images must be **linux/amd64**: use the amd64 tag (the release
manifest list includes it).

**Linux VM sandboxes** (`sandbox_class=LINUX_VM`) cannot be built from a Dockerfile or the
declarative builder: push the image to a registry and create the snapshot from that reference.

Commands sent through a provider's process API may bypass the image `ENTRYPOINT` (not verified
for Daytona), so run `macbox doctor` once after creating a sandbox, and `Xvfb :99 &` (or `xvfb-run -a ...`)
before Electron tests.

## Darling (macOS userland): unverified

The image includes Darling (amd64 only). The snapshot sets `MACBOX_BOOT_DARLING=1`, so the
entrypoint tries to boot the Darling container at start and logs the result to stderr. Darling
mounts an overlay and creates namespaces through its setuid launcher; whether Daytona container
sandboxes allow that is unknown. If `darling shell sw_vers` fails, try a Linux VM sandbox. Check
with `cat /etc/macbox-darling && darling shell sw_vers`, then the smoke test in
[docs/INSTALL.md](../../docs/INSTALL.md#check-any-install).

## Limits (docs/research/sandbox-templates.md, "Daytona limits", "Daytona kvm/session/snapshot")

| | Value |
|---|---|
| Per-sandbox default | 1 vCPU / 1 GB / 3 GiB disk |
| Organisation maximum | 4 vCPU / 8 GB / 10 GB disk (largest preset `daytona-vm-large`); higher via support |
| Tier pools | Tier 1 (10 vCPU) to Tier 4 (500 vCPU / 1000 GiB / 5000 GiB) |
| Auto-stop | 15 min default (0 disables); VM auto-pause 60 min |
| Memory snapshots | Linux VM sandboxes only (pause/resume, forks); containers have none |
| Nested KVM | Linux VM sandboxes, after support enables it (`kvm=True` / `--kvm`) |

The macbox image is several GB (Swift, Rust, LLVM toolchains) and the 10 GB org disk maximum
leaves little room for an Xcode-derived SDK and build caches. Ask Daytona support for a larger
disk before using it for iOS builds.

## vphone: does not fit (at default limits)

4 vCPU / 8 GB / 10 GB is far below vphone's 8+ threads, 16 GB RAM and 100 GB disk
(vphone-linux.md:59,63). Daytona's nested KVM does not help: vphone's KVM path needs Apple
Silicon with a patched kernel, and an x86 `/dev/kvm` cannot accelerate an arm64 iOS guest
(docs/research/arm64-kvm-hosts.md). Whether Daytona VMs expose `/dev/vhost-vsock` is
undocumented. Run `macbox-probe-vphone` in a sandbox to check.

## Status

Not executed against Daytona (no account). The image is the one verified on E2B
(templates/e2b/README.md).
