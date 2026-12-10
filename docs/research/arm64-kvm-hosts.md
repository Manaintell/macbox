# arm64-kvm-hosts

You can rent production ARM64 KVM today on AWS Graviton bare metal and Oracle Ampere bare metal, but the vphone iOS-under-KVM path has only been shown on an Apple Silicon Mac running Linux with a patched Asahi-derived kernel. Nobody has tried it on Graviton or Ampere, so no source says whether it works there.

**AWS.** Graviton .metal instances run KVM: Firecracker, which is KVM-based, is tested on m6g, m7g, m8g and m9g .metal. EC2 nested virtualization for ordinary (non-metal) instances covers Intel families only, so on Graviton you need .metal. us-east-1 on-demand prices from AWS's price file dated 2026-12-09:
- c6g.metal $2.176/h
- c7g.metal $2.32/h
- m7g.metal $2.6112/h
- c8g.metal-24xl $3.82848/h
- m8g.metal-24xl $4.30848/h
- c9g.metal-48xl $8.34624/h

a1.metal is not in that us-east-1 price file.

**Other providers.**
- Oracle BM.Standard.A1.160 (160 OCPU, 1024 GB, Ampere Altra) works out to $3.136/h. I computed that from the per-OCPU and per-GB rates; Oracle does not quote a shape price.
- Hetzner Cloud says nested virtualization is not possible. Its Robot RX Ampere servers are not orderable right now ("currently unable to offer any RX servers").
- Equinix Metal shut down on 2026-06-30.
- Scaleway's pages returned 403, so its offer is unknown.

**Apple Silicon.** macOS 15 added VZGenericPlatformConfiguration.nestedVirtualizationSupported/Enabled. It needs M3 or later according to an Apple forum thread and E2B's runtime README, not Apple's header. That gives a Linux guest /dev/kvm, but whether vphone's patched KVM and an iOS guest with 16K pages work nested is undocumented.

**Sandbox platforms.** The task guessed none expose KVM, but two do. Daytona Linux VM sandboxes expose /dev/kvm if enabled for your organization. Modal VM Sandboxes offer nested virtualization to select Enterprise customers. gVisor (Modal's default runtime) does not support KVM. Cloudflare Containers says nothing about KVM and expects linux/amd64 images. E2B hosted is undocumented. An x86 /dev/kvm cannot accelerate an arm64 iOS guest.

**Monthly cost (730 h).** c7g.metal is about $1,694, m8g.metal-24xl about $3,145 and OCI A1.160 about $2,289. Per EC2 Mac host: mac2 $474.50, mac2-m2 $640.94, mac-m4 $897.90, mac-m4pro $1,438.10. Mac hosts have a 24-hour minimum, for example $21.07 for mac2-m2. EC2 Mac runs macOS, where vphone-cli runs natively under Virtualization.framework; Graviton has no GPU, so vphone there would use the lavapipe (software) GPU path.

## Facts

- **vphone KVM requirement**: vphone-linux's KVM path is documented only for an Apple Silicon Mac running Omarchy-M's linux-aurora kernel with the patched linux-aurora-kvm kernel. Only an M1 Pro (16 KiB pages, 16 GB) was tested; 'M2 should work in principle'.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/docs/KVM.md:1-18_
- **vphone KVM requirement**: The kernel patch adds exits for Apple's own system registers (Op0 3, CRn 11/15), every hvc, and GICv3 ICC_* accesses. GXF/SPRR and Apple PAC are emulated in QEMU (apple-virt.c), while SPTM/TXM/XNU run natively with genter/gexit rewritten to hvc. A guest reboot is not supported.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/docs/KVM.md:138,145-155,160-175_
- **vphone KVM requirement**: Grepping the 1488-line kernel patch found no MIDR/ARCH_APPLE host check. The patch targets the linux-aurora 7.2.11 tree, and QEMU refuses to start if the kernel's fast-path layout version (KVM_CAP_ARM_APPLE_FAST=258) does not match.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/kvm/linux-aurora-kvm/0001-kvm-arm64-userspace-exits-for-apple-guests.patch (grep); kvm/README.md:5-12; docs/KVM.md:60-70_
- **vphone on 4K hosts**: run-vphone.sh uses a sealed memfd for guest RAM only when the host page size is >= 16 KiB. Otherwise guest RAM goes in /dev/shm (memory-backend-file, align=2M), so 4K-page hosts (such as Graviton with AL2023) follow a different, non-KVM-tested memory path.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/run-vphone.sh:113-129_
- **vphone resources**: Under KVM: SMP=6, MEM=6G, plus about 4 GB for the GPU stack. vphoned answers about 60 s after QEMU starts.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/docs/KVM.md:3-6,15-17,111-114_
- **Graviton CPU features (QEMU model, not a vendor statement)**: QEMU's neoverse-n1 and neoverse-v1 models set ID_AA64MMFR0=0x101125, which decodes to TGran16=1 (16 KiB granule supported) plus 4K and 64K. neoverse-n1 ID_AA64ISAR1=0x100001 (APA=API=0: no pointer authentication). neoverse-v1 ID_AA64ISAR1=0x0011000001211032 (APA=3: PAuth present). Graviton2 and Ampere Altra use N1 cores; Graviton3 uses V1. N1-class hosts therefore lack the PAuth the Apple guest's PAC code may need natively.  
  _source: https://raw.githubusercontent.com/qemu/qemu/master/target/arm/tcg/cpu64.c lines 688-689 (n1), 768-769 (v1)_
- **AWS Graviton bare-metal KVM**: Firecracker (a KVM-based VMM) lists m6g.metal (Graviton 2), m7g.metal (Graviton 3), m8g.metal-24xl/48xl (Graviton 4) and m9g.metal-48xl (Graviton 5) among its tested platforms.  
  _source: https://raw.githubusercontent.com/firecracker-microvm/firecracker/main/README.md (Tested platforms table, lines 143-160)_
- **AWS nested virtualization**: EC2 nested virtualization on non-metal instances is supported only on Intel families: M7i, M7i-flex, M8i, M8id, M8i-flex, C7i, C7i-flex, C8i, C8id, C8i-flex, R7i, R7iz, R8i, R8id, R8i-flex, X8i, I7i, I7ie. No Graviton family is listed. AWS recommends bare metal for performance-sensitive hardware-virtualization workloads.  
  _source: https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html_
- **AWS Graviton metal pricing us-east-1 (on-demand Linux)**: AWS price file published 2026-12-09T23:16:59Z (hourly): c6g.metal $2.176 (64 vCPU/128 GiB); c6gd.metal $2.4576; m6g.metal $2.464 (64/256); r6g.metal $3.2256; c7g.metal $2.32 (64/128); c7gd.metal $2.903; c7gn.metal $3.9936; m7g.metal $2.6112 (64/256); r7g.metal $3.4272; g5g.metal $2.744; x2gd.metal $5.344; c8g.metal-24xl $3.82848 (96/192); c8g.metal-48xl $7.65696 (192/384); m8g.metal-24xl $4.30848 (96/384); m8g.metal-48xl $8.61696; r8g.metal-24xl $5.65536; c9g.metal-48xl $8.34624 (192/384); m9g.metal-48xl $9.39264 (192/768). a1.metal does not appear in the us-east-1 file.  
  _source: https://b0.p.awsstatic.com/pricing/2.0/meteredUnitMaps/ec2/USD/current/ec2-ondemand-without-sec-sel/US%20East%20(N.%20Virginia)/Linux/index.json_
- **EC2 Mac pricing us-east-1**: On-demand Dedicated Host prices (hourly): mac2 (M1, 8 cores/16 GiB) $0.65; mac2-m2 (M2, 8 cores/24 GiB) $0.878; mac-m4 (M4, 10 cores/24 GiB) $1.23; mac2-m2pro $1.56; mac-m4pro (14 cores/48 GiB) $1.97; mac1 (x86) $1.083; mac2-m1ultra $5.00; mac-m4max $6.25; mac-m3ultra $12.50.  
  _source: https://b0.p.awsstatic.com/pricing/2.0/meteredUnitMaps/ec2/USD/current/dedicatedhost-ondemand.json (published 2026-12-09); specs: https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-mac-instances.html_
- **EC2 Mac 24h minimum**: 'Mac instances are available only as bare metal instances on Dedicated Hosts, with a minimum allocation period of 24 hours before you can release the Dedicated Host. You can launch one Mac instance per Dedicated Host.' They are On-Demand only (no Spot or Reserved), with Savings Plans available. Billing is per second with a 24-hour minimum allocation period.  
  _source: https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-mac-instances.html; https://aws.amazon.com/ec2/instance-types/mac/; https://aws.amazon.com/ec2/dedicated-hosts/pricing/_
- **Monthly cost comparison (730 h, computed)**: Computed at 730 h: c6g.metal $1,588; c7g.metal $1,694; m7g.metal $1,906; c8g.metal-24xl $2,795; m8g.metal-24xl $3,145; c9g.metal-48xl $6,093; OCI BM.Standard.A1.160 about $2,289. EC2 Mac: mac2 $474.50; mac2-m2 $640.94; mac-m4 $897.90; mac-m4pro $1,438.10. The 24h minimum charge is mac2 $15.60, mac2-m2 $21.07, mac-m4 $29.52.  
  _source: Computed from the AWS price files above and the Oracle rates below_
- **Oracle Cloud Ampere pricing**: Pay-as-you-go: A1 $0.01/OCPU-h and $0.0015/GB-h (a $0 free-tier tier also exists); A2 $0.014/OCPU-h and $0.002/GB-h; A4 $0.0138/OCPU-h and $0.0027/GB-h; A4 Ax $0.019 and $0.0084. Oracle's price list says the A1 free-tier usage 'is shared across Bare Metal, Virtual Machine, and Container Instances.'  
  _source: https://apexapps.oracle.com/pls/apex/cetools/api/v1/products/?currencyCode=USD (parts B93297/B93298, B109529/B109530, B112145/B112146, B112532/B112533); https://www.oracle.com/cloud/price-list/_
- **Oracle bare-metal Arm shapes**: BM.Standard.A1.160: 160 OCPU (1 OCPU = 1 hardware thread), 1024 GB, Ampere Altra Q80-30 at 3.0 GHz, 2x50 Gbps. That costs about $3.136/h, which I computed as 160x$0.01 + 1024x$0.0015. BM.Standard.A4.48: 48 OCPU (2 cores each), 768 GB, AmpereOne M A06-36M, 1x3.84 TB NVMe. A2 exists only as VM shapes. The shapes page says nothing about nested virtualization.  
  _source: https://docs.oracle.com/en-us/iaas/Content/Compute/References/computeshapes.htm_
- **Hetzner**: Hetzner Cloud FAQ: 'Can I run virtual machines on cloud servers, or rather is nested virtualization possible?' Answer: 'No, this is not possible on cloud server.' This covers CAX Arm VMs. The Robot RX (Ampere, 80-core) matrix page says 'Unfortunately, we are currently unable to offer any RX servers', and the rx170/rx220 product URLs return 404 (fetched 2026-12-10).  
  _source: https://docs.hetzner.com/cloud/servers/faq/; https://www.hetzner.com/dedicated-rootserver/matrix-rx/_
- **Hetzner RX historical price (secondary)**: At its 2022 launch the RX170 (Altra Q80-30, 128 GB) cost EUR 169/mo and the RX220 (256 GB) EUR 219/mo, plus a setup fee. Neither is currently orderable.  
  _source: https://hetzner.com/press-release/07-22-ampere-altra-based-dedicated-servers/ (seen only in a search summary, not fetched)_
- **Equinix Metal**: 'Equinix Metal will officially reach its end-of-life on June 30, 2026 at 11:59 PM PST.' Its Ampere bare metal is no longer an option.  
  _source: https://docs.equinix.com/metal/eos-faq_
- **Apple nested virtualization API**: VZGenericPlatformConfiguration has class property nestedVirtualizationSupported and instance property nestedVirtualizationEnabled, both API_AVAILABLE(macos(15.0)). Header: 'Nested virtualization is only available on some hardware and software configurations. It may also be disabled by policy.' The default is NO. The header names no chip requirement.  
  _source: /Library/Developer/CommandLineTools/SDKs/MacOSX27.0.sdk/System/Library/Frameworks/Virtualization.framework/Versions/A/Headers/VZGenericPlatformConfiguration.h:36-57; Go binding: /private/tmp/claude-501/s/289008262194/scratchpad/src/vz/platform.go:39-68_
- **Apple nested virtualization hardware**: An Apple forum post paraphrases the docs as nested virtualization 'requires an M3 or later'. Apple DTS: 'The only way to get a definitive answer to this is to read the isNestedVirtualizationSupported property on the target hardware.' E2B's runtime README says the Apple silicon VM setup 'needs an M3 or newer and macOS 15 or newer'. The property sits on the Generic (Linux) platform only, not VZMacPlatformConfiguration.  
  _source: https://developer.apple.com/forums/thread/860473; https://github.com/e2b-dev/runtime/blob/main/embed/compose/README.md; https://developer.apple.com/forums/thread/827663_
- **Linux arm64 nested KVM (secondary)**: An LWN commenter says arm64 nested virtualization support 'was just merged in 6.16', so the guest kernel must be at least that new to run KVM inside a VZ Linux VM. This is a comment, not a primary kernel source.  
  _source: https://lwn.net/Articles/1038896_
- **Apple Silicon page sizes (secondary)**: Apple M1 supports 4K and 16K page sizes but not 64K, according to an LKML post and a Red Hat bug. Asahi uses 16K kernels.  
  _source: https://lore.kernel.org/lkml/9405dfb2-01ea-d11c-5e8a-f0db5db73204@gmx.com/T/; https://bugzilla.redhat.com/show_bug.cgi?id=2001569 (seen only in search summaries)_
- **Sandbox: gVisor/Modal**: gVisor: 'Usage of KVM from within the sandbox is not supported.' Modal VM Sandboxes are 'isolated by hardware virtualization (KVM)'; 'Nested virtualization is available for select customers on the Enterprise plan'; 'linux/arm64 support is in public beta, and currently does not support Memory Snapshots.'  
  _source: https://gvisor.dev/docs/user_guide/compatibility/; https://modal.com/docs/guide/vm-sandboxes.md_
- **Sandbox: Daytona**: 'Daytona provides nested virtualization for Linux VM sandboxes.' 'Nested virtualization exposes KVM (/dev/kvm) inside the guest.' It must be enabled for the organization through support, using kvm: true or --kvm. CPU architecture is not stated on the page.  
  _source: https://www.daytona.io/docs/en/linux-sandboxes/_
- **Sandbox: Cloudflare Containers**: 'Each container instance runs in a microVM with its own kernel and network.' 'Containers should be built for the linux/amd64 architecture.' The page says nothing about /dev/kvm or nested virtualization.  
  _source: https://developers.cloudflare.com/containers/platform-details/architecture/_
- **Sandbox: E2B**: Self-hosted E2B runtime needs 'Linux x86-64 or arm64 with KVM and a 4 KiB-page kernel', and 'arm64 needs kernel 6.10 or newer'. The public docs I reached do not say whether hosted E2B sandboxes expose /dev/kvm inside the guest.  
  _source: https://github.com/e2b-dev/runtime/blob/main/embed/compose/README.md_
- **vphone on macOS**: vphone-cli runs iOS on an Apple Silicon Mac with Apple's Virtualization.framework, which is the native path on an EC2 Mac host. The vphone-ios-runner CI harness uses TCG with no KVM and no GPU, and needs 16+ vCPU and 32 GB.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/README.md:25; /Users/krishnabenna/mac-template/docs/research/vphone-ios-runner.md:3,11_

## Unknowns

- Whether vphone-linux's KVM backend (linux-aurora-kvm patch + apple-virt.c GXF/SPRR/PAC emulation) works on a non-Apple arm64 host at all (Graviton, Ampere Altra/AmpereOne). It has been tested only on an M1 Pro. Open questions: native execution of Apple PAC code on QARMA hardware, N1-class cores (Graviton2/Altra) with no PAuth, Apple-only instructions (e.g. AMX) in the guest, porting the patch to a mainline or Amazon Linux kernel, and 4K-page hosts.
- Whether a Linux VM on an M3/M4 Mac with nestedVirtualizationEnabled can run vphone's patched KVM, and whether a nested L2 guest can use the 16K translation granule iOS needs. I found no source either way.
- Which exact chips report isNestedVirtualizationSupported=true. Apple's header names no chip; 'M3 or later' comes from forum and third-party sources, and M2 is disputed in the LWN comments.
- Graviton4/5 (Neoverse V2) ID-register details. QEMU has no neoverse-v2 model in the lines I checked, and I found no primary AWS statement of TGran16 or PAuth for Graviton.
- Whether hosted E2B sandboxes expose /dev/kvm, and which CPU architecture Daytona KVM sandboxes use (an x86 /dev/kvm cannot accelerate an arm64 iOS guest).
- Scaleway's ARM offers (COPARM1/AMP2 status, any Ampere Elastic Metal) and Apple-silicon Mac mini pricing: the pages returned 403.
- Whether OCI A1/A2/A4 VM shapes expose nested virtualization (not stated on the shapes page). Also the OCI Always Free A1 quotas, which apply to bare metal too, but I did not capture the amounts.
- Spot and Savings Plan prices for Graviton metal, and a1.metal availability or price in any region (it is absent from the us-east-1 file).
- Current Hetzner RX pricing and restock timing; Hetzner server auction availability of RX machines.
- How many KVM vphone guests fit per Graviton metal host. Sizing from SMP=6/MEM=6G+4G is an inference, and Graviton has no GPU, so vphone there would use the lavapipe software path.

## Recommendation

Keep TCG on x86 as the production default and treat ARM64 KVM as an experiment. Before buying ARM capacity, spend one day on an on-demand c7g.metal (Graviton3, which has PAuth; $2.32/h, no minimum) to test whether linux-aurora-kvm can be ported and the vphone guest boots under KVM. Skip Graviton2 (c6g) and Ampere Altra (Hetzner RX, OCI A1), whose N1 cores lack PAuth in QEMU's model of them.

If the spike works, Graviton .metal is the only readily rentable, hourly-billed ARM KVM option. OCI BM.Standard.A1.160 (about $3.14/h) is the alternative, after the same PAuth check. Do not plan on Hetzner Cloud CAX (no nested virtualization), Hetzner RX (not orderable), Equinix Metal (shut down) or EC2 nested virtualization (Intel only).

If the spike fails, the realistic ways to accelerate vphone are:
- EC2 Mac running vphone-cli natively under Virtualization.framework: mac2-m2 at $0.878/h, about $641/mo, with a 24h minimum.
- Owned M1/M2 hardware running Asahi Linux with linux-aurora-kvm.

For agent-sandbox hosting, an arm64 /dev/kvm is needed. Daytona KVM sandboxes and Modal Enterprise VM sandboxes offer nested KVM, but their architecture is unconfirmed, so ask each vendor for arm64 nested KVM before relying on either.
