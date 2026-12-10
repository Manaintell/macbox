# macbox on Cloudflare (Sandbox SDK / Containers)

```sh
cd templates/cloudflare
npm install
# build the macbox image locally first (amd64), or set MACBOX_IMAGE in the Dockerfile ARG:
docker buildx build --platform linux/amd64 -f ../../docker/Dockerfile -t macbox-sandbox:latest ../..
npx wrangler secret put MACBOX_WORKER_TOKEN        # >= 32 random characters
npx wrangler deploy
curl -H "Authorization: Bearer $TOKEN" "https://macbox-sandbox.<subdomain>.workers.dev/doctor?id=demo"
```

Files:

- `Dockerfile`: `FROM $MACBOX_IMAGE`, plus the standalone `sandbox` binary copied from
  `docker.io/cloudflare/sandbox:0.12.14` as the `ENTRYPOINT` (Cloudflare docs, "Using arbitrary
  base images"). The macbox entrypoint runs as its `CMD` child (capability report, Xvfb on `:99`).
- `wrangler.jsonc`: `containers` (`class_name: Sandbox`, `image: ./Dockerfile`,
  `instance_type: standard-4`), the `Sandbox` Durable Object binding and the `new_sqlite_classes`
  migration, as on the Sandbox SDK "Get Started" page.
- `src/index.ts`: a Worker with one authenticated route, `GET /doctor?id=...`, which runs
  `macbox --json doctor`. Add your own routes; do not expose arbitrary command execution.

**Version lines.** The live docs (read 2026-12-10) describe the stable SDK 0.12.x used here.
docs/research/sandbox-templates.md describes the 1.0 preview (`@cloudflare/sandbox@next`, a
`sandbox-shim` binary at `/usr/local/bin/sandbox-shim`, `cloudflare.config.ts` /
`scheduling_policy: durable_object`). Keep the npm package and the image tag on the same line.

## Darling (macOS userland): unverified

The image includes Darling (amd64 only). The container CMD runs the macbox entrypoint with
`MACBOX_BOOT_DARLING=1`, which tries to boot the Darling container at start (result on stderr).
Cloudflare containers are microVMs, so Darling's overlay mount may work, but this has not been
tried. Check with `cat /etc/macbox-darling && darling shell sw_vers`.

## Limits (docs/research/sandbox-templates.md, "Cloudflare limits", "Cloudflare session/snapshot")

| | Value |
|---|---|
| Largest predefined instance | `standard-4`: 4 vCPU, 12 GiB RAM, 20 GB disk (custom types via `vcpu`/`memoryMib`/`diskMb`; account defaults raisable through your account team) |
| Image size | must not exceed the instance disk |
| Architecture | linux/amd64 only |
| Isolation | microVM with its own kernel per instance |
| Lifetime | up to 6 h after the Durable Object goes inactive (`setInactivityTimeout`); no guaranteed minimum |
| Disk | ephemeral; snapshots are filesystem-only, max 20 GB, 30 days, need the durable-object scheduling policy |

The macbox image is several GB; with a 20 GB disk, keep `WITH_VPHONE=0` and mount or download
the darwin SDK per sandbox rather than baking it.

## vphone: does not fit

4 vCPU / 12 GiB / 20 GB is below vphone's 8+ threads, 16 GB RAM and 100 GB disk, and Cloudflare
documents neither `/dev/vhost-vsock` nor `/dev/kvm` (docs/research/sandbox-templates.md,
docs/research/arm64-kvm-hosts.md). Use Cloudflare for builds, signing and Electron tests.

## Status

Not deployed or type-checked by the macbox authors (no Cloudflare account or npm install in the
build environment). Run `npm run typecheck` against the installed package first.
