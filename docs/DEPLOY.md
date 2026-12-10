# Deploying macbox

This guide covers every supported way to run macbox in production:

1. [Release artifacts](#1-release-artifacts): binaries and the container image.
2. [Hosted agent sandboxes](#2-hosted-agent-sandboxes) (E2B, Daytona, Modal, Cloudflare, Vercel).
3. [`macboxd` on a Linux VM](#3-macboxd-on-a-linux-vm) behind TLS (systemd, Caddy or nginx).
4. [The Mac host agent](#4-mac-host-agent-hostsmacbox-host) (`hosts/macbox-host`, launchd).
5. [vphone and KVM hosts](#5-vphone-hosts-x86-tcg-asahi-kvm-graviton) (x86 TCG, Asahi M1/M2, Graviton).
6. [Capacity planning](#6-capacity-planning).
7. [Security checklist](#7-security-checklist).
8. [Upgrade and rollback](#8-upgrade-and-rollback).

> **Status.** The image (`docker/Dockerfile`) has been **built on E2B's remote builder and
> verified end to end in E2B sandboxes** (2026-12-10: CLI, doctor, mac-cc compile, Darling
> boot/install/launch/screenshot/shutdown). It has not been built with a local Docker daemon;
> the CI `docker` job is the first BuildKit build. The Daytona, Modal, Cloudflare and Vercel
> templates are written from the provider docs and not run. Install steps per platform:
> [INSTALL.md](INSTALL.md). See [Verification status](#9-verification-status).

The topology most deployments end up with:

```
 agents (MCP / HTTP)
        |
        v
 +--------------------+    HTTPS (TLS proxy)   +---------------------------+
 | sandbox (template) | ---------------------> | Linux VM: macboxd         |  builds, sessions
 |  macbox CLI / MCP  |                        |  (+ vphone if the host    |
 |  xtool, rcodesign, |                        |   has vhost-vsock, 16+ GB)|
 |  Node + Xvfb       |                        +---------------------------+
 +--------------------+                                    |
        |                                                  | SSH (simctl) or HTTPS/tunnel
        |                                                  v
        |                                      +---------------------------+
        +------------------------------------> | Mac: macbox-host (launchd)|
                                               |  macOS VMs (max 2), Sim,  |
                                               |  AX/CGEvent UI control    |
                                               +---------------------------+
```

## 1. Release artifacts

Pushing a tag `vX.Y.Z` runs `.github/workflows/release.yml`:

| Artifact | Where | Notes |
|---|---|---|
| `macbox-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz` | GitHub Release | `macbox`, `macboxd`, README, this guide. Built on Ubuntu 24.04: needs glibc >= 2.39 |
| `macbox-vX.Y.Z-aarch64-unknown-linux-gnu.tar.gz` | GitHub Release | built natively on `ubuntu-24.04-arm` |
| `macbox-vX.Y.Z-aarch64-apple-darwin.tar.gz` | GitHub Release | built on `macos-15` |
| `SHA256SUMS` | GitHub Release | `sha256sum -c SHA256SUMS` (Linux) / `shasum -a 256 -c SHA256SUMS` (macOS) |
| `ghcr.io/<owner>/<repo>:X.Y.Z`, `:X.Y`, `:latest` | GHCR | multi-arch (linux/amd64 + linux/arm64; **Darling only on amd64**). Pre-release tags (`v1.2.0-rc.1`) get only `:1.2.0-rc.1` |

The image contains **no Apple software**. The release fails if `scripts/ci/check-image-policy.sh`
finds an Apple artifact (`*.xip`, `*.ipsw`, `MacOSX*.sdk*`, `*.xtoolsdk`, `darwin.artifactbundle`,
...) or an Apple-SDK marker, if the image runs as root, or if the entrypoint writes anything to
stdout (which would corrupt `macbox mcp`).

### The image

`docker/Dockerfile` (details in `docker/README.md`) is the ONE production image. It is
single-stage so the same file builds with BuildKit and with E2B's `fromDockerfile` builder.

| Component | Notes |
|---|---|
| `macbox`, `macboxd` | from this workspace |
| Darling `v0.1.20260608` (amd64 only), pipe-safe `darling` shim, `darling-boot` | pinned release debs, SHA-256 checked; prefix `~/.darling` prebuilt when the builder allows (E2B: yes; plain `docker build`: usually not, created on first use); corecrypto fix applied. Needs `--privileged` under Docker (unverified) |
| `mac-cc`, `mac-bundle`, clean-room headers, GUI helpers | `runtime/scripts`, `runtime/sdk`, `runtime/gui`; Mach-O from Linux with clang-18 + ld64.lld, no Apple SDK |
| Xvfb, xdotool, ImageMagick | `macbox --backend darling` display, input, screenshots |
| Swift 6.4 (noble), xtool (extracted AppImage + offline toolset tarballs), rcodesign 0.29.0 (prebuilt, SHA-256 per arch) | iOS / macOS builds and signing |
| Rust stable + `aarch64/x86_64-apple-darwin`, LLVM 18, osxcross **source** | osxcross toolchain only in private images |
| Node.js LTS (`NODE_MAJOR`, default 24, verified against `SHASUMS256.txt`) | Electron / Playwright |
| Xvfb + Electron/Chromium runtime libraries (`WITH_ELECTRON=1`, default) | `xvfb-run -a ...`, or `MACBOX_START_XVFB=1` |
| vphone-linux build dependencies (`WITH_VPHONE=1`, off by default) | Ubuntu 24.04 lacks libtatsu / libimobiledevice-glue, so the vphone-cli restore tools still need a newer distro or the host |
| `macbox-entrypoint` | capability report on **stderr** (`macbox doctor`, Darling status, `/dev/kvm`, `/dev/vhost-vsock`, `/dev/shm`, `vm.max_map_count`), then `exec "$@"`; `MACBOX_ENTRYPOINT_QUIET=1` skips it, `MACBOX_BOOT_DARLING=1` boots Darling first |
| `HEALTHCHECK` | `macbox --version`; plus `MACBOXD_HEALTH_URL` (e.g. `http://127.0.0.1:7700/healthz`) when macboxd runs inside |
| user | `macbox` (uid 1000, passwordless sudo), `/workspace` |

Apple files come in at run time (mounts) or through a **private** derived image:
`docker/Dockerfile.private` installs a `darwin.xtoolsdk` from a named build context
(`--build-context apple=/srv/apple`) through a bind mount, and labels the result
`dev.macbox.contains-apple-sdk=true`. For the osxcross toolchain, build
`docker/Dockerfile.osxcross` with `--build-context sdk=<dir>` on top of the public image
(docker/README.md). Push both only to a private registry.

## 2. Hosted agent sandboxes

Templates live in [`templates/`](../templates/README.md); install steps in
[INSTALL.md](INSTALL.md). E2B builds `docker/Dockerfile` itself (`templates/e2b/build.mjs`,
aliases `macbox` 2 vCPU / 4 GB and `macbox-6g` 4 vCPU / 6 GB, Darling container running in the
snapshot); the others start `FROM` the published image. Summary (resource sources:
docs/research/sandbox-templates.md):

| Provider | Max resources | Use it for | Darling | vphone |
|---|---|---|---|---|
| E2B | 8 vCPU / 8 GiB (Hobby), +25/50 GiB disk | builds, signing, Darling GUI apps, Electron tests | **verified** | no (no vhost-vsock in public kernels) |
| Daytona | 4 vCPU / 8 GB / 10 GB (org max) | light builds | unverified | no |
| Modal | 64 cores / 336 GiB / 512 GiB | heavy builds; vphone experiments (`runtime="vm"`) | unverified (`runtime="vm"`) | unproven |
| Cloudflare | 4 vCPU / 12 GiB / 20 GB | builds behind a Worker | unverified | no |
| Vercel | 8/16 (Pro), 32/64 (Ent.), 64 GB disk | builds | unverified | unproven |

Run `macbox-probe-vphone` (shipped in the image) inside a new sandbox before relying on vphone
there. Until a probe passes, iOS devices run on a dedicated host (section 5) or a Mac (section 4),
and sandboxes reach them through `macboxd` or `[remote]` SSH.

## 3. `macboxd` on a Linux VM

`macboxd` is the multi-session HTTP daemon (`crates/macbox-server`). Facts used below come from
its source (`src/main.rs`, `src/config.rs`, `src/auth.rs`, `src/api.rs`):

- Flags: `--config/-c <macboxd.toml>`, `--listen <addr>`, `--data-dir <dir>`,
  `--log-format json|text` (stderr, default json), `--insecure-dev` (no tokens; local testing
  only), `--hash-token` (reads a token on stdin, prints its sha256 hex).
- Tokens: `MACBOXD_TOKENS_FILE` (one `<sha256-hex> [label]` per line; the label is the session
  owner) and/or `MACBOXD_TOKEN` (plaintext, hashed at startup). It refuses to start without a
  token unless `--insecure-dev`.
- Defaults: `listen = 127.0.0.1:7700`, `data_dir = /var/lib/macboxd`, at most 8 sessions, 4 per
  owner, **1 vphone session** (vphone sessions share one VM directory, QMP socket and CID),
  30 min idle reaper, 2 GiB upload limit, 180 s request / 3 h long-request timeouts.
- Routes: `GET /healthz` (liveness, no auth), `GET /readyz` (readiness: not shutting down and
  `data_dir/sessions` exists), `GET /metrics` (Prometheus text; bearer token unless
  `public_metrics = true`), `/v1/sessions/...`, `/v1/builds/...`, and a per-session live stream
  under `/v1/sessions/{id}/stream` (WebSocket / MJPEG, so the proxy must allow upgrades and
  must not buffer).
- `RUST_LOG` controls log verbosity (default `info`). SIGTERM drains for `shutdown_grace_secs`
  (default 10 s) and then shuts sessions down.

### 3.1 Install

```sh
# as root on Ubuntu 24.04 / Debian 13 (glibc >= 2.39)
VER=v0.1.0; T=x86_64-unknown-linux-gnu          # or aarch64-unknown-linux-gnu
curl -fLO https://github.com/<owner>/<repo>/releases/download/$VER/macbox-$VER-$T.tar.gz
curl -fLO https://github.com/<owner>/<repo>/releases/download/$VER/SHA256SUMS
grep " macbox-$VER-$T.tar.gz\$" SHA256SUMS | sha256sum -c -
install -d /opt/macbox/$VER && tar -xzf macbox-$VER-$T.tar.gz -C /opt/macbox/$VER --strip-components=1
ln -sfn /opt/macbox/$VER /opt/macbox/current
ln -sfn /opt/macbox/current/macbox /usr/local/bin/macbox
ln -sfn /opt/macbox/current/macboxd /usr/local/bin/macboxd

useradd --system --create-home --home-dir /var/lib/macbox --shell /usr/sbin/nologin macbox
install -d -o macbox -g macbox -m 0750 /var/lib/macboxd /srv/projects
install -d -o root -g macbox -m 0750 /etc/macboxd
```

Builds also need the toolchain (Swift 6.4, xtool, rcodesign, the darwin SDK). The simplest way
is to run macboxd **in the container image** (3.4); on a bare VM install them as
`docker/Dockerfile` does and run `macbox doctor` as the `macbox` user.

### 3.2 Configuration and tokens

`/etc/macboxd/macboxd.toml` (unknown keys are rejected: `deny_unknown_fields`):

```toml
listen = "127.0.0.1:7700"          # loopback only; TLS terminates in the proxy
data_dir = "/var/lib/macboxd"
allowed_build_roots = ["/srv/projects"]   # empty = builds refused
public_metrics = false

[limits]
max_sessions = 8
max_sessions_per_owner = 2
session_idle_timeout_secs = 1800

[limits.max_sessions_per_backend]
vphone = 1

[macbox.vphone]                     # same schema as macbox.toml (README.md)
vm_dir = "/var/lib/macbox/vphone/vm"
vsock = "vhost"                     # REQUIRED with stock vphone-linux QEMU (section 5.1); the
                                    # default "uds" needs QEMU from the unmerged vsock-uds branch
```

Tokens (one per client; the label becomes the session owner):

```sh
TOKEN="$(openssl rand -hex 32)"                       # give this to the client, once
printf %s "$TOKEN" | macboxd --hash-token | sed 's/$/ agent-fleet-a/' >> /etc/macboxd/tokens
chown root:macbox /etc/macboxd/tokens && chmod 0640 /etc/macboxd/tokens
```

Revoke a client by deleting its line and restarting macboxd.

### 3.3 systemd unit

`/etc/systemd/system/macboxd.service`:

```ini
[Unit]
Description=macboxd - macbox multi-session daemon
Documentation=https://github.com/<owner>/<repo>/blob/main/docs/DEPLOY.md
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=macbox
Group=macbox
Environment=MACBOXD_TOKENS_FILE=/etc/macboxd/tokens
Environment=RUST_LOG=info
ExecStart=/usr/local/bin/macboxd --config /etc/macboxd/macboxd.toml --log-format json
Restart=on-failure
RestartSec=5
# shutdown_grace_secs (10 s) + device shutdown; vphone guests can take longer to power off.
TimeoutStopSec=120
KillSignal=SIGTERM
LimitNOFILE=65536

# Hardening. Builds write only under data_dir, the project roots and the macbox home (SDKs).
NoNewPrivileges=yes
ProtectSystem=strict
ReadWritePaths=/var/lib/macboxd /var/lib/macbox /srv/projects
PrivateTmp=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictSUIDSGID=yes
LockPersonality=yes
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_VSOCK
# vphone hosts: QEMU needs /dev/vhost-vsock and /dev/kvm (if any); do not set PrivateDevices.

[Install]
WantedBy=multi-user.target
```

```sh
systemctl daemon-reload && systemctl enable --now macboxd
curl -fsS http://127.0.0.1:7700/healthz && curl -fsS http://127.0.0.1:7700/readyz
journalctl -u macboxd -f            # JSON lines
```

### 3.4 Alternative: macboxd in the container image

```sh
docker run -d --name macboxd --restart unless-stopped \
  -p 127.0.0.1:7700:7700 \
  -e MACBOXD_TOKENS_FILE=/etc/macboxd/tokens \
  -e MACBOXD_HEALTH_URL=http://127.0.0.1:7700/healthz \
  -v /etc/macboxd:/etc/macboxd:ro \
  -v macboxd-data:/var/lib/macboxd \
  -v /srv/projects:/srv/projects \
  -v macbox-swift-sdks:/home/macbox/.swiftpm/swift-sdks \
  ghcr.io/<owner>/<repo>:X.Y.Z \
  macboxd --config /etc/macboxd/macboxd.toml --listen 0.0.0.0:7700
```

The container runs as uid 1000 (`macbox`), so the mounted files must be readable and writable by
that uid: `chgrp -R 1000 /etc/macboxd && chmod 0640 /etc/macboxd/tokens /etc/macboxd/macboxd.toml`
(directory `0750`), and `chown -R 1000:1000 /srv/projects`. Inside the container macboxd must
listen on `0.0.0.0`; publishing to `127.0.0.1` on the host keeps it behind the proxy. With `MACBOXD_HEALTH_URL` set, the image HEALTHCHECK also probes
`/healthz`. For vphone add `--device /dev/vhost-vsock --shm-size=12g --security-opt
seccomp=unconfined` (docker/README.md "Running the iOS VM").

### 3.5 TLS

macboxd speaks plain HTTP. Terminate TLS in a reverse proxy on the same VM. Requirements from
the API: WebSocket upgrades and unbuffered responses for `/v1/sessions/{id}/stream`, uploads up
to `max_upload_bytes` (2 GiB), and long requests (boot, install: up to 3 h).

**Caddy** (automatic certificates):

```caddyfile
macbox.example.com {
	request_body {
		max_size 2GB
	}
	@metrics path /metrics
	handle @metrics {
		@notinternal not remote_ip 10.0.0.0/8 192.168.0.0/16
		respond @notinternal 403
		reverse_proxy 127.0.0.1:7700
	}
	handle {
		reverse_proxy 127.0.0.1:7700 {
			flush_interval -1
			transport http {
				read_timeout 3h
				write_timeout 3h
			}
		}
	}
}
```

**nginx**:

```nginx
map $http_upgrade $connection_upgrade { default upgrade; '' close; }

server {
    listen 443 ssl http2;                 # nginx >= 1.25.1 prefers `listen 443 ssl;` + `http2 on;`
    server_name macbox.example.com;
    ssl_certificate     /etc/letsencrypt/live/macbox.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/macbox.example.com/privkey.pem;
    ssl_protocols TLSv1.2 TLSv1.3;

    client_max_body_size 2g;
    proxy_request_buffering off;

    location = /metrics {
        allow 10.0.0.0/8;
        deny all;
        proxy_pass http://127.0.0.1:7700;
    }
    location / {
        proxy_pass http://127.0.0.1:7700;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_buffering off;              # MJPEG / WebSocket stream
        proxy_read_timeout 3h;
        proxy_send_timeout 3h;
    }
}
```

Firewall: open only 443 (and 22 from an admin network). Never expose 7700.

## 4. Mac host agent (`hosts/macbox-host`)

`macbox-host` gives macOS VMs (Virtualization.framework, at most **2** running per Mac) and UI
control of the Simulator and macOS apps (Accessibility, CGEvent, ScreenCaptureKit). Full details:
`hosts/macbox-host/README.md` and `API.md`. Deployment summary:

1. **Hardware:** Apple silicon (macOS guests need arm64), macOS 14+. EC2: `mac2*` / `mac-m4*`
   Dedicated Hosts (24 h minimum allocation; mac1 is Intel and cannot run macOS guests).
2. **Build and sign** (the binary needs the `com.apple.security.virtualization` entitlement):

   ```sh
   cd hosts/macbox-host
   swift build -c release && swift test
   scripts/sign.sh                                   # ad hoc; SIGN_IDENTITY=... for Developer ID
   sudo install -m 755 .build/release/macbox-host /usr/local/libexec/macbox-host
   sudo scripts/sign.sh /usr/local/libexec/macbox-host
   ```

3. **Service user:** a dedicated user `macbox` with **automatic login**. It must run as a
   **LaunchAgent in that user's GUI session**, not a LaunchDaemon: AX, CGEvent and
   ScreenCaptureKit need a window-server session, and since macOS 15 starting a VM needs the
   unlocked login keychain.
4. **Token** (>= 32 characters; the daemon exits 78 without one):

   ```sh
   mkdir -p ~/.config/macbox-host && umask 077 && openssl rand -hex 32 > ~/.config/macbox-host/token
   ```

5. **launchd:**

   ```sh
   cp hosts/macbox-host/launchd/dev.macbox.host.plist ~/Library/LaunchAgents/   # edit paths first
   launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.macbox.host.plist
   launchctl kickstart -k gui/$(id -u)/dev.macbox.host
   tail -f ~/Library/Logs/macbox-host.log
   ```

6. **TCC:** grant Accessibility and Screen Recording to the `macbox-host` binary (System
   Settings, once over Screen Sharing, or MDM for Accessibility). Ad hoc grants are lost on every
   rebuild; a Developer ID signature keeps them. `GET /v1/info` lists what is missing.
7. **Network:** keep the default `127.0.0.1:7420` bind; reach it through an SSH tunnel, SSM port
   forwarding, WireGuard/Tailscale, or a TLS proxy on the Mac. It has no built-in TLS.
8. **Data:** keep `--data-dir` and VM images on the same APFS volume (`clonefile(2)`); monitor
   free space.
9. **Licensing:** the macOS SLA allows up to two additional macOS instances per Apple computer
   for listed purposes and restricts service-bureau use. Get legal review before serving several
   customers from one Mac (hosts/macbox-host/README.md "Licensing").

For the **iOS Simulator over SSH** only (no macbox-host), set `[remote] host = "user@mac"` in
`macbox.toml`; the Mac needs Xcode and key-based SSH (`ssh -o BatchMode=yes`).

## 5. vphone hosts (x86 TCG, Asahi KVM, Graviton)

### 5.1 x86_64 Linux with TCG (the supported default)

Requirements (docs/research/vphone-linux.md:23,59,63; vphone-ios-runner.md:9,11,21):

- 8+ threads (16+ vCPU recommended), 16 GB RAM (32 recommended), about 100 GB free on
  btrfs/XFS to create the VM (about 16 GB once finished), a Vulkan driver (Mesa lavapipe works
  headless), no GPU and no KVM needed.
- `/dev/vhost-vsock` (`modprobe vhost_vsock`), `vm.max_map_count = 1048576`, `/dev/shm` at least
  the guest RAM.
- Ubuntu 25.04+/Debian 13+/Fedora/Arch for the vphone-linux build (Ubuntu 24.04 lacks
  libtatsu / libimobiledevice-glue).
- Expect 1-5 min to unlock and about 20 s per cold app launch under TCG.

```sh
echo vhost_vsock | sudo tee /etc/modules-load.d/vhost-vsock.conf
sudo modprobe vhost_vsock
echo 'vm.max_map_count = 1048576' | sudo tee /etc/sysctl.d/90-vphone.conf && sudo sysctl --system
scripts/vphone-setup.sh build && scripts/vphone-setup.sh check && scripts/vphone-setup.sh steps
```

Give the `macbox` user access to `/dev/vhost-vsock` (a udev rule or group), and point
`[macbox.vphone]` in `macboxd.toml` at the VM **with `vsock = "vhost"`**. The built-in default
is `vsock = "uds"`, for which macbox passes `-device virtio-vsock-uds-pci`; that device exists
only in QEMU built from the unmerged `vsock-uds` branch (scripts/vphone-setup.sh,
docs/research/vphone-linux.md:23), so the stock QEMU built above does not have it and QEMU
would refuse to start:

```toml
[macbox.vphone]
vm_dir = "/var/lib/macbox/vphone/vm"
vsock = "vhost"
```

One vphone session per macboxd (default
`max_sessions_per_backend.vphone = 1`): run one macboxd per VM host.

### 5.2 Apple Silicon running Linux (Asahi), M1/M2: vphone under KVM

Documented only for an Apple Silicon Mac running the Omarchy-M linux-aurora kernel with the
patched **linux-aurora-kvm** kernel; tested on an **M1 Pro** (16 KiB pages, 16 GB), "M2 should
work in principle" (docs/research/arm64-kvm-hosts.md, vphone-linux docs/KVM.md). Resources under
KVM: SMP=6, MEM=6G plus about 4 GB for the GPU stack; vphoned answers about 60 s after QEMU
starts. QEMU refuses to start if the kernel's fast-path layout version does not match, and guest
reboot is not supported. Use owned M1/M2 hardware; this is the fastest known vphone path.

### 5.3 Graviton / Ampere bare metal: experimental

Graviton `.metal` instances run KVM, but nobody has run vphone's KVM path on a non-Apple arm64
host. The research recommends a one-day spike on **c7g.metal** (Graviton3, has pointer
authentication; $2.32/h on demand, no minimum) and skipping Graviton2 / Ampere Altra (N1 cores,
no PAuth in QEMU's model). EC2 nested virtualization is Intel-only, so non-metal Graviton cannot
run KVM at all. 4K-page hosts take a different, non-KVM-tested guest-memory path. If the spike
fails, use x86 TCG (5.1), Asahi (5.2), or EC2 Mac with vphone-cli under Virtualization.framework.

## 6. Capacity planning

Planning figures from the research notes; nothing here is measured yet (see docs/BENCHMARKS.md
for the benchmark plan).

| Workload | vCPU | RAM | Disk | Special |
|---|---|---|---|---|
| Sandbox: `macbox build` (xtool / SwiftPM / cargo) | 4-8 | 8-16 GB | image (several GB) + SDK + 5-20 GB caches | darwin SDK mounted or private image |
| Sandbox: SDK creation from `Xcode.xip` | 4+ | 4+ GB | `.xip` + extraction; osxcross packaging up to 45 GB free | once per Xcode version |
| Sandbox: Electron tests (Xvfb + Playwright) | 2-4 | 4-8 GB | 5 GB | `WITH_ELECTRON=1` |
| macboxd (control plane only) | 1-2 | 1-2 GB | data_dir: uploads up to 2 GiB each | builds run in-process: size as the build row x `max_concurrent_builds` (default 2) |
| vphone VM, x86 TCG | 8 min, 16+ recommended | 16 min, 32 recommended | 100 GB to create, ~16 GB per VM + overlay | vhost-vsock, `/dev/shm` >= MEM, one VM per macboxd |
| vphone VM, Asahi KVM | 6 (SMP) + host | 6 GB + ~4 GB GPU | as above | linux-aurora-kvm kernel |
| macOS VM on a Mac (macbox-host) | per VM config | per VM config | APFS clones (grow with writes) | max 2 running VMs per Mac |

Reference prices (us-east-1 on demand, 2026-12-09, docs/research/arm64-kvm-hosts.md): c7g.metal
$2.32/h (~$1,694/month); m8g.metal-24xl $4.31/h; EC2 mac2-m2 $0.878/h (~$641/month, 24 h
minimum); mac-m4 $1.23/h.

## 7. Security checklist

- [ ] **No Apple files in public artifacts.** Release only through `release.yml` (policy check);
      never push an image built with `--build-context sdk=` or `Dockerfile.private` to a public
      registry; never commit `.xip`, `.ipsw`, SDKs, VM bundles or WDA builds.
- [ ] **Secrets at run time only.** `.p12`, App Store Connect keys and tokens are mounted or
      injected as provider secrets, never baked into images (check-image-policy scans for
      `*.p12` / `*.p8`).
- [ ] **macboxd:** loopback bind; TLS proxy in front; one token per client in
      `MACBOXD_TOKENS_FILE` (hashes only, file mode 0640); never `--insecure-dev` outside a
      laptop; `/metrics` restricted; `allowed_build_roots` as narrow as possible;
      `allowed_config_overrides` free of host paths and commands (`vphone.vphone_dir`,
      `vphone.extra_qemu_args`, `remote.host`, `sign.*`).
- [ ] **systemd hardening** as in 3.3; run as the unprivileged `macbox` user.
- [ ] **macbox-host:** loopback bind + tunnel/proxy; the token is equivalent to control of the
      Mac's GUI session (treat like root); a dedicated service user with nothing else logged in;
      one host or user per tenant.
- [ ] **Containers:** the image runs as `macbox` but has passwordless sudo for sandbox
      ergonomics. For multi-tenant macboxd containers, drop it with `--security-opt
      no-new-privileges` and do not add `--privileged`. vphone needs `seccomp=unconfined` today
      (AF_VSOCK); prefer a dedicated VM host over relaxing seccomp on a shared one.
- [ ] **Supply chain:** pin images by digest in production; CI runs `cargo deny` (advisories,
      licences, sources) and hadolint; Dependabot keeps actions and crates current; xtool can be
      pinned with `XTOOL_RELEASE` + three SHA256 build args (docker/README.md).
- [ ] **Licensing:** Apple's Xcode/SDK and macOS SLAs (README.md "Legal",
      hosts/macbox-host/README.md "Licensing") are your responsibility.

## 8. Upgrade and rollback

**Binaries (macboxd on a VM).** Versions live side by side under `/opt/macbox/<version>` with
`/opt/macbox/current` as a symlink (3.1).

1. Read the release notes. macboxd rejects unknown config keys, so validate the config with the
   new binary before switching: start it on a spare port as the `macbox` user,
   `MACBOXD_TOKENS_FILE=/etc/macboxd/tokens /opt/macbox/<new>/macboxd --config
   /etc/macboxd/macboxd.toml --listen 127.0.0.1:7701 --data-dir "$(mktemp -d)"`, check
   `curl -fsS http://127.0.0.1:7701/readyz`, then stop it.
2. Drain: stop sending new sessions (take the VM out of your load balancer), then wait until
   `GET /v1/sessions` is empty or the idle reaper has closed them. A restart ends live sessions
   (SIGTERM drains open connections for `shutdown_grace_secs`, then shuts devices down).
3. `ln -sfn /opt/macbox/<new> /opt/macbox/current && systemctl restart macboxd`, then check
   `/healthz`, `/readyz` and the logs.
4. **Rollback:** point `current` back to the previous version and restart. Keep the previous
   config file too, since a config using new keys will not load in an older macboxd.

**Images.** Deploy by digest (`ghcr.io/<owner>/<repo>@sha256:...`, printed by the release's
`image-manifest` job). Roll back by redeploying the previous digest. Provider templates (E2B
template, Daytona snapshot, Cloudflare deployment) are rebuilt from the new tag; keep the
previous template/snapshot until the new one passes `macbox doctor` and your smoke tests.

**Private derived images.** Rebuild `Dockerfile.private` on every base upgrade; xtool's
offline tarball versions are tied to the xtool release (docker/README.md), so an SDK installed by
an old image may need `xtool sdk install` again.

**macbox-host.** Rebuild, re-sign, reinstall, `launchctl kickstart -k`. Ad hoc builds lose TCC
grants on every rebuild (re-grant, or use a Developer ID signature). The daemon powers VMs off on
SIGTERM and resets sessions recorded as running to `stopped` at start-up, so plan upgrades when
no VM is in use. Rollback: reinstall the previous binary (keep it next to the new one).

**vphone VMs.** Keep the VM bundle and the qcow2 overlay independent of macbox versions; take a
stopped-state copy of `Disk.qcow2`, `nvram.bin` and `SEPStorage` before upgrading
vphone-linux (scripts/vphone-setup.sh `snapshot` explains the caveats).

## 9. Verification status

| Item | Status |
|---|---|
| `.github/workflows/*.yml` | actionlint clean, YAML parses; **never run on GitHub** |
| `deny.toml` | TOML parses; licence list built from `cargo metadata`; cargo-deny not run locally |
| `docker/Dockerfile` | **built on E2B's remote builder** (`fromDockerfile`) and verified in E2B sandboxes (templates/e2b/README.md); not built with BuildKit locally (no Docker daemon); hadolint 2.14 clean (info only) |
| `docker/Dockerfile.private`, `Dockerfile.osxcross` | hadolint clean; never built (they need Apple inputs) |
| Darling under `docker run --privileged` | unverified |
| `scripts/install-ubuntu.sh` | shellcheck clean; not run on a bare machine (same steps as the Dockerfile) |
| `docker/entrypoint.sh`, `healthcheck.sh`, `scripts/ci/*.sh`, `templates/**/*.sh` | `bash -n`; exercised locally on macOS where possible (package-release, entrypoint stdout cleanliness, probe, argument validation); shellcheck not run locally |
| Templates | E2B: built and verified (templates/e2b/README.md). Daytona, Modal, Cloudflare, Vercel: not deployed (no accounts); Cloudflare config from the live Sandbox SDK docs (0.12.14) |
| macboxd unit, proxies | written from macboxd's source; not run |
