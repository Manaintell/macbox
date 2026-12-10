# sandbox-templates

I checked how to package a custom image for five agent sandboxes (E2B, Daytona, Modal, Cloudflare Sandbox, Vercel Sandbox) and whether vphone fits in each. All five accept a Dockerfile or OCI image, so packaging macbox is easy on every one. Running vphone inside them is a different question, and none is shown to work.

First, the "~4-6 GB RAM" assumption in the task is optimistic. The repo's research docs give vphone-linux on x86 (TCG) defaults of SMP=8 and MEM=8G. They give a minimum host of 8 threads, 16 GB RAM and 100 GB disk, and the vphone-ios-runner CI asks for 16+ vCPU and 32 GB (docs/research/vphone-linux.md:59,63; docs/research/vphone-ios-runner.md:11). The VM disk (Disk.img) is a 64 GiB sparse file (vphone-linux.md:67).

Second, /dev/kvm does not decide the fit. vphone's KVM mode needs Apple Silicon running a patched linux-aurora-kvm kernel (vphone-linux.md:61). On x86 it runs under TCG, QEMU's software emulator, with no KVM at all. So the KVM offers from Daytona (kvm=True) and Modal (enable_nested_virt) do nothing for vphone.

The real blocker is /dev/vhost-vsock. vphoned is the only path for installing apps and uploading files, and it is reached over host vhost-vsock. The alternative that avoids it, VSOCK=uds, exists only in an unmerged QEMU branch (vphone-linux.md:23).
- **E2B:** its public guest-kernel configs have CONFIG_VHOST_VSOCK and CONFIG_VIRTUALIZATION switched off, and CONFIG_MODULES too.
- **Modal (gVisor runtime):** gVisor's source tree has no vsock socket type and no vhost or KVM device.
- **Daytona VMs, Modal VMs, Cloudflare and Vercel:** none of them say whether vhost-vsock is available.

Third, on resources alone, Modal fits easily (up to 64 cores, 336 GiB RAM, 512 GiB root disk). Vercel Pro or Enterprise is next (8 vCPU/16 GB or 32 vCPU/64 GB, but a fixed 64 GB disk). E2B is tight (8 vCPU / 8 GiB by default, at most 25 or 50 GiB of free disk). Daytona (4 vCPU / 8 GB / 10 GB disk) and Cloudflare (4 vCPU / 12 GiB / 20 GB) are too small at their default limits.

Finally, vphone-ios-runner says never to publish the VM, the DDI (Xcode's developer disk image) or the WDA (WebDriverAgent) build (vphone-ios-runner.md license note). So a public template should contain only macbox and QEMU tooling. Users would supply or build the iOS VM themselves, which takes two IPSWs (about 12.5 GB), root, usbmuxd, usbip, about 60 GB and about an hour (vphone-linux.md:65).

## Facts

- **vphone requirements**: vphone-linux defaults are SMP=8 and MEM=8G, and the KVM path uses SMP=6 / MEM=6G. The x86 host minimum is 8 threads (12+ recommended), 16 GB RAM (32 recommended) and 100 GB disk. It needs /dev/shm with at least MEM free, /dev/vhost-vsock read/write, and vm.max_map_count >= 1048576. No KVM is needed on x86 because it runs under TCG.  
  _source: /Users/krishnabenna/mac-template/docs/research/vphone-linux.md:59,63_
- **vphone requirements**: The vphone-ios-runner CI host needs 16+ vCPU, 32 GB RAM, the vhost_vsock module, no GPU and no KVM. Its docker run uses --device /dev/vhost-vsock, --shm-size=12g and seccomp=unconfined, because the default seccomp profile blocks socket(AF_VSOCK). Guest RAM is a file in /dev/shm.  
  _source: /Users/krishnabenna/mac-template/docs/research/vphone-ios-runner.md:9,11,21_
- **vphone requirements**: vsock modes: VSOCK=vhost adds `-device vhost-vsock-pci,guest-cid=$CID` and needs /dev/vhost-vsock on the host. VSOCK=uds uses virtio-vsock-uds-pci, which exists only in the unmerged QEMU branch vsock-uds. The VM bundle's Disk.img is a 64 GiB sparse file.  
  _source: /Users/krishnabenna/mac-template/docs/research/vphone-linux.md:23,67_
- **vphone requirements**: KVM works only on an Apple Silicon Mac running Linux with the patched linux-aurora-kvm kernel, so nested /dev/kvm on an x86 cloud sandbox does not speed vphone up.  
  _source: /Users/krishnabenna/mac-template/docs/research/vphone-linux.md:61_
- **E2B format**: The current format is the Template SDK: Template().fromImage()/fromDockerfile()/fromTemplate() with .setStartCmd(), built with Template.build(template, name, {cpuCount, memoryMB, minFreeDiskMb}). In CLI v2.26.1 the command is `e2b template create <name> -d <Dockerfile> --cpu-count N --memory-mb M --min-free-disk-mb D -c <start-cmd> --ready-cmd <cmd>`; it looks for e2b.Dockerfile or Dockerfile by default. e2b.toml is legacy, and `e2b template migrate` converts e2b.Dockerfile plus e2b.toml to the SDK format. The base image needs /etc/os-release (Debian/Ubuntu, Fedora/RHEL, Arch or Alpine).  
  _source: https://docs.e2b.dev/sdk-reference/cli/v2.26.1/template.md ; https://docs.e2b.dev/template/quickstart.md ; https://docs.e2b.dev/template/base-image.md_
- **E2B limits**: Max 8 vCPU and 8 GiB on Hobby. Pro is '8+' (contact support), and Enterprise is custom. Free disk on top of the image is 10 GiB by default on Hobby and 20 GiB on Pro, and can be raised with minFreeDiskMb to at most 25 GiB (Hobby) or 50 GiB (Pro). Builds are capped at 1 hour, and the build /tmp is RAM-backed at about 3.9 GB. The default RAM conflicts between pages: 512 MiB for the base template versus 1024 MiB for builds without memoryMB.  
  _source: https://docs.e2b.dev/billing.md ; https://docs.e2b.dev/faq/build-limits.md ; https://docs.e2b.dev/template/build.md ; https://docs.e2b.dev/template/base-image.md_
- **E2B session/snapshot**: Max continuous runtime is 1 h on Hobby and 24 h on Pro, and it resets on pause/resume. Pause saves both filesystem and memory, with a filesystem-only mode available. Paused sandboxes are kept indefinitely unless a paused retention is set. Snapshots and forks also capture memory.  
  _source: https://docs.e2b.dev/billing.md ; https://docs.e2b.dev/sandbox/persistence.md_
- **E2B kvm/vsock**: E2B's public Firecracker guest-kernel configs (e2b-dev/fc-kernels, x86_64 6.1.158, commit 82a58ea) contain `# CONFIG_VIRTUALIZATION is not set`, `# CONFIG_VHOST_VSOCK is not set` and `# CONFIG_MODULES is not set`, and only CONFIG_VIRTIO_VSOCKETS=y (guest side). This points to no /dev/kvm and no /dev/vhost-vsock. It is an inference from the repo; I did not confirm which kernel production runs. E2B PR #1849 (nested QEMU/KVM Windows template) was closed unmerged; it needed a guest kernel with CONFIG_KVM_INTEL and put E2B Cloud out of scope.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/fc-kernels/configs/x86_64/6.1.158.config:595,742,2181 ; https://github.com/e2b-dev/E2B/pull/1849_
- **Daytona format**: Container snapshots can be built from an image, a Dockerfile (`daytona-v0 snapshot create NAME --dockerfile ./Dockerfile`, or Image.from_dockerfile in the SDK) or the declarative builder. Images must be AMD64. Linux VM snapshots (sandbox_class=LINUX_VM) cannot be built from a Dockerfile or the declarative builder: push the image to a registry and create the snapshot from that image reference.  
  _source: https://www.daytona.io/docs/en/snapshots.md ; https://www.daytona.io/docs/en/declarative-builder.md ; https://www.daytona.io/docs/en/linux-sandboxes.md_
- **Daytona limits**: The per-sandbox default is 1 vCPU / 1 GB / 3 GiB. The org maximum is 4 vCPU / 8 GB / 10 GB disk, and the largest preset is daytona-vm-large (4/8/10). Tier pools range from Tier 1 (10 vCPU, 10 or 20 GiB RAM depending on the table, 30 GiB disk) to Tier 4 (500/1000/5000), and higher limits are available from support.  
  _source: https://www.daytona.io/docs/en/sandboxes.md ; https://www.daytona.io/docs/en/limits.md_
- **Daytona kvm/session/snapshot**: Linux VM sandboxes support nested virtualization (/dev/kvm, kvm=True or `--kvm`) once your organization is enabled by support. They also support pause/resume with memory, memory snapshots and forks. Containers have no memory snapshots. Auto-stop defaults to 15 min and 0 disables it; VM auto-pause defaults to 60 min.  
  _source: https://www.daytona.io/docs/en/linux-sandboxes.md_
- **Modal format**: Images come from modal.Image.from_dockerfile('Dockerfile'), Image.from_registry(...) or .dockerfile_commands([...]). Pass them to modal.Sandbox.create(app=..., image=..., runtime='vm'|'gvisor', cpu=(req,limit), memory=(req,limit), timeout=...). The default platform is linux/amd64.  
  _source: https://modal.com/docs/guide/existing-images.md ; https://modal.com/docs/guide/runtime-and-platform.md ; https://modal.com/docs/guide/sandbox-resources.md_
- **Modal limits**: The maximum for CPU-only sandboxes is 64 physical cores (1 core = 2 vCPU) and 336 GiB RAM. The default request is 0.125 cores / 128 MiB with bursting. The VM runtime root filesystem is a fixed 512 GiB; the general per-container disk quota is 512 GiB, and ephemeral_disk for Functions goes up to 3 TiB. Sandbox timeout defaults to 5 min, with a maximum of 24 h.  
  _source: https://modal.com/docs/guide/resources.md ; https://modal.com/docs/guide/sandbox-resources.md ; https://modal.com/docs/guide/sandboxes.md_
- **Modal kvm/snapshot**: There are two runtimes, gVisor and a VM runtime (microVM with its own kernel on KVM). Nested virtualization is available only to select Enterprise customers through experimental_options={'enable_nested_virt': True}. Memory snapshots are alpha: they expire after 7 days, terminate the sandbox when taken, and must restore on the same instance type. Filesystem and directory snapshots have a default TTL of 30 days.  
  _source: https://modal.com/docs/guide/runtime-and-platform.md ; https://modal.com/docs/guide/sandbox-snapshots.md_
- **gVisor vsock**: gVisor's pkg/sentry/socket has only control, hostinet, netfilter, netlink, netstack, plugin and unix (no vsock). pkg/sentry/devices has memdev, nvproxy, rdmaproxy, tpuproxy, ttydev and tundev (no kvm or vhost). From this I infer that Modal's gVisor runtime cannot provide AF_VSOCK or /dev/vhost-vsock.  
  _source: git ls-tree of google/gvisor HEAD 6e59b26 (clone at /private/tmp/claude-501/s/289008262194/scratchpad/src/gvisor)_
- **Cloudflare format**: Sandbox SDK 1.0 uses a Dockerfile that must include `COPY --from=docker.io/cloudflare/sandbox:<VERSION> /usr/local/bin/sandbox-shim /usr/local/bin/sandbox-shim` (a static linux/amd64 helper). It is configured in cloudflare.config.ts (defineContainer with schedulingPolicy 'durable-object' and images.workspace.dockerfile) or in wrangler containers[].images with scheduling_policy 'durable_object', plus the nodejs_compat flag. The 0.x SDK instead used FROM docker.io/cloudflare/sandbox:<ver> as its base.  
  _source: https://developers.cloudflare.com/sandbox/reference/index.md ; https://developers.cloudflare.com/sandbox/sdk/configuration/dockerfile/index.md_
- **Cloudflare limits**: The largest predefined instance type is standard-4 (4 vCPU, 12 GiB, 20 GB disk). Custom types use vcpu/memoryMib/diskMb. Account defaults are 4 vCPU, 12 GiB and 20 GB disk per instance, and image size must not exceed the instance disk; these defaults can be raised through your account team. Containers must be linux/amd64. Each instance runs in a microVM with its own kernel.  
  _source: https://developers.cloudflare.com/containers/platform/limits/index.md ; https://developers.cloudflare.com/containers/concepts/architecture/index.md_
- **Cloudflare session/snapshot**: After the Durable Object goes inactive, an instance keeps running for up to 6 h (setInactivityTimeout). Cloudflare does not guarantee any minimum runtime. Disk is ephemeral. Snapshots cover the filesystem only (no memory), are limited to 20 GB, last 30 days and need the durable_object scheduling policy.  
  _source: https://developers.cloudflare.com/sandbox/concepts/lifetime/index.md ; https://developers.cloudflare.com/containers/guides/snapshots/index.md ; https://developers.cloudflare.com/containers/platform/limits/index.md_
- **Vercel format**: Custom OCI images are pushed to Vercel Container Registry (`vercel vcr build docker . repo:tag --push`, linux/amd64 by default, or --platform linux/arm64) and used with Sandbox.create({image}). Sandbox does not run ENTRYPOINT/CMD; start processes with runCommand(). Image limits: 2 GB per compressed layer, 15 GB total compressed, 2,000,000 filesystem entries.  
  _source: https://vercel.com/docs/sandbox/concepts/images.md ; https://vercel.com/docs/container-registry/limits-and-pricing.md_
- **Vercel limits**: Max vCPU / memory is 4 / 8 GB on Hobby, 8 / 16 GB on Pro and 32 / 64 GB on Enterprise, with 2 GB per vCPU. Disk is a fixed 64 GB of ephemeral NVMe. Max session duration is 45 min on Hobby and 24 h on Pro and Enterprise; it resets on stop and resume. Isolation is a Firecracker microVM with sudo, Docker and FUSE allowed.  
  _source: https://vercel.com/docs/vercel-sandbox/pricing.md ; https://vercel.com/docs/sandbox/concepts/security.md_
- **Vercel snapshot**: Persistent sandboxes automatically snapshot the filesystem on stop. A manual snapshot() captures the filesystem and stops the sandbox. Snapshots expire 30 days after last use by default and can be set never to expire. No memory snapshot is documented.  
  _source: https://vercel.com/docs/vercel-sandbox/concepts/snapshots.md_

## Unknowns

- Whether /dev/vhost-vsock, or a loadable vhost_vsock module, exists in Daytona Linux VMs, Modal VM-runtime sandboxes, Cloudflare container microVMs or Vercel Firecracker microVMs. None of their docs mention it.
- Whether E2B production sandboxes run the kernel configs in e2b-dev/fc-kernels. The no-vhost-vsock finding is inferred from that public repo.
- Whether vphone boots and stays usable under TCG with MEM below 8G (for example 6G inside an 8 GiB E2B sandbox), and how slow it is on 4 vCPU (Daytona, Cloudflare). The research docs only list SMP=4 as an option for fewer cores.
- How much of the 64 GiB sparse Disk.img is actually used after restore, plus the qcow2 overlay growth. This decides whether E2B (25/50 GiB free), Vercel (64 GB fixed), Cloudflare (20 GB) or Daytona (10 GB) can hold a VM.
- The /dev/shm size and whether it can be resized on each platform, which matters because GFX=1 puts guest RAM in /dev/shm, and whether vm.max_map_count can be raised to 1048576.
- Whether QEMU TCG (JIT, executable mmap) works or performs acceptably under gVisor on Modal.
- Whether the vsock-uds QEMU branch is usable in production. It would remove the need for /dev/vhost-vsock.
- Daytona's ceiling for Linux VMs above 4 vCPU / 8 GB / 10 GB through support, since Windows presets go to 16 GiB / 50 GiB. The two Tier 1 RAM figures (10 vs 20 GiB) also conflict.
- E2B's maximum base-image size, which the docs say appears only in the error message, and the Pro ceiling beyond '8+'.
- Whether running iOS or the DDI on these third-party clouds is allowed under Apple's terms (vphone-ios-runner flags this legal risk).

## Recommendation

Ship macbox as a lightweight image template on all five platforms. Each takes a Dockerfile or OCI image:
- **E2B:** Template().fromDockerfile, or `e2b template create`.
- **Daytona:** `snapshot create --dockerfile`, or a registry image for VMs.
- **Modal:** Image.from_dockerfile.
- **Cloudflare:** a Dockerfile with the sandbox-shim COPY line plus the durable_object config.
- **Vercel:** push the image to VCR.

Do not bake in the iOS VM, DDI or WDA. Users bring or build their own.

Treat vphone-in-sandbox as unproven until probed. In a fresh sandbox on each platform, run:

`ls -l /dev/vhost-vsock /dev/kvm; sudo modprobe vhost_vsock; python3 -c "import socket;socket.socket(40,1)"; df -h /dev/shm /; nproc; free -g; sysctl vm.max_map_count`

Then try a TCG boot with SMP=8 and MEM=6G.

The order to probe, by resources:
1. **Modal VM runtime** (`runtime='vm'`, cpu=8, memory=16384): it has headroom and a 512 GiB disk.
2. **Vercel Pro or Enterprise** (8+ vCPU, 16 GB+, but a fixed 64 GB disk).
3. **E2B Pro** after asking support for more than 8 GiB.

Skip Daytona and Cloudflare unless their support raises the defaults (4 vCPU / 10–20 GB disk). Avoid Modal's gVisor runtime: its source has no vsock.

Wherever /dev/vhost-vsock is missing, the only route is the unmerged vsock-uds QEMU branch (VSOCK=uds). Owning and maintaining that patch is the deciding work item. KVM or nested-virt offers do not help, because vphone's KVM path needs an Apple Silicon host.

Until the probe passes, document "vphone requires a dedicated Linux host (≥16 vCPU, 32 GB, vhost_vsock)" as the supported setup, with sandboxes for build and orchestration only.
