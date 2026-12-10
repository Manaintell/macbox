#!/usr/bin/env bash
# vphone-setup.sh - helper for macbox's iOS-in-QEMU backend (vphone-linux).
#
# What it does:
#   build     clone YahiaAngelo/vphone-linux at a pinned commit and run its own setup.sh
#             (dependencies, sources, QEMU + reims-vgpu build). Builds only; never creates a VM.
#   check     run vphone-linux's tools/check-host.sh plus macbox's own sandbox checks.
#   steps     print the MANUAL steps to create the VM from IPSWs YOU supply.
#   overlay   create Disk.qcow2 (a qcow2 overlay over Disk.img) in a VM bundle so that the root
#             disk can carry snapshots and per-session writes can be thrown away.
#   snapshot  print how to take the "macbox-ready" snapshot, and its caveats.
#
# What it never does: download IPSWs or any other Apple file, run create-vm.sh, or start a VM.
#
# Facts and citations: docs/research/vphone-linux.md, docs/research/critic.md, and the
# vphone-linux docs (SETUP.md, CREATE-ON-LINUX.md, run-vphone.sh) at the pinned commit.

set -euo pipefail

PROG="$(basename "$0")"
VPHONE_REPO="${VPHONE_REPO:-https://github.com/YahiaAngelo/vphone-linux.git}"
# v0.6 (the commit docs/research/vphone-linux.md was written against; vphone-ios-runner's
# ci/Dockerfile pins the same commit as VPHONE_LINUX_REF=5c4e0ec).
VPHONE_REF="${VPHONE_REF:-5c4e0ec33c0189ee10d484d965848b3b9d37e39f}"
VPHONE_DIR="${VPHONE_DIR:-$HOME/vphone-linux}"

usage() {
  cat <<EOF
Usage: $PROG <command> [args]

Commands:
  build [--dir DIR] [--ref COMMIT] [-y]
        Clone vphone-linux into DIR (default: \$VPHONE_DIR or ~/vphone-linux) at COMMIT
        (default: $VPHONE_REF) and run its ./setup/setup.sh deps, sources and build phases.
        -y passes -y to setup.sh (no prompts before sudo apt/dnf).
        Must NOT run as root (setup.sh refuses). Clone straight to the final path: a built tree
        cannot be moved (cargo and meson record absolute paths).
  check [--dir DIR]
        Host checks: vphone-linux's tools/check-host.sh, /dev/vhost-vsock, /dev/shm, KVM.
  steps [--dir DIR]
        Print the manual VM-creation steps (you supply the IPSWs).
  overlay VM_DIR
        Create VM_DIR/Disk.qcow2 backed by VM_DIR/Disk.img (relative backing path).
  snapshot [VM_DIR]
        Print how to take and restore the "macbox-ready" snapshot.
  -h, --help
EOF
}

die() { printf '%s: error: %s\n' "$PROG" "$*" >&2; exit 1; }
info() { printf '==> %s\n' "$*"; }
warn() { printf '%s: warning: %s\n' "$PROG" "$*" >&2; }

# Read --dir/--ref/-y style options shared by several commands.
parse_common() {
  ASSUME_YES=0
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --dir) [ "$#" -ge 2 ] || die "--dir requires an argument"; VPHONE_DIR="$2"; shift ;;
      --ref) [ "$#" -ge 2 ] || die "--ref requires an argument"; VPHONE_REF="$2"; shift ;;
      -y|--yes) ASSUME_YES=1 ;;
      *) die "unknown argument: $1" ;;
    esac
    shift
  done
}

# --- build -------------------------------------------------------------------------------------
cmd_build() {
  parse_common "$@"
  [ "$(uname -s)" = Linux ] || die "vphone-linux builds on Linux only"
  [ "$(id -u)" != 0 ] || die "do not run as root: vphone-linux's setup.sh refuses (it asks for sudo itself)"
  command -v git >/dev/null 2>&1 || die "git is required"

  # vphone-linux SETUP.md:98-99: Ubuntu 24.04 and older lack libimobiledevice-glue / libtatsu.
  if [ -r /etc/os-release ]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    case "${ID:-}:${VERSION_ID:-}" in
      ubuntu:2[0-4].*)
        warn "Ubuntu ${VERSION_ID} is too old for vphone-linux (needs Ubuntu 25.04+, Debian 13+, Fedora, Arch); expect the deps phase to fail" ;;
      debian:1[0-2]|debian:[0-9])
        warn "Debian ${VERSION_ID} is too old for vphone-linux (needs Debian 13+)" ;;
    esac
  fi

  if [ -d "$VPHONE_DIR/.git" ]; then
    info "Using existing checkout $VPHONE_DIR"
    git -C "$VPHONE_DIR" fetch -q origin "$VPHONE_REF" || warn "could not fetch $VPHONE_REF; using what is checked out"
  else
    [ ! -e "$VPHONE_DIR" ] || die "$VPHONE_DIR exists and is not a git checkout"
    info "Cloning $VPHONE_REPO into $VPHONE_DIR"
    git clone -q "$VPHONE_REPO" "$VPHONE_DIR"
  fi
  git -C "$VPHONE_DIR" checkout -q "$VPHONE_REF"
  info "vphone-linux at $(git -C "$VPHONE_DIR" rev-parse --short HEAD)"

  local yes=()
  [ "$ASSUME_YES" = 1 ] && yes=(-y)
  # setup.sh phases: deps, sources, build, release, all (setup/setup.sh:5-8). We stop before
  # "release", which downloads vphone-cli's release bundle; run it yourself when you are ready
  # (it carries the open-source OpenAVB/OpenSEP ROMs and vphoned, SETUP.md step 3).
  local phase
  for phase in deps sources build; do
    info "setup/setup.sh $phase"
    (cd "$VPHONE_DIR" && ./setup/setup.sh "$phase" ${yes[@]+"${yes[@]}"})
  done

  local qemu="$VPHONE_DIR/qemu/build/qemu-system-aarch64"
  if [ -x "$qemu" ]; then
    info "Built $qemu"
    # Capture first: under pipefail, `qemu ... | grep -q` can fail with SIGPIPE (141).
    local devices
    devices="$("$qemu" -device help 2>/dev/null || true)"
    if case "$devices" in *'"virtio-vsock-uds-pci"'*) true ;; *) false ;; esac; then
      info "This QEMU has virtio-vsock-uds-pci: macbox's default vsock = \"uds\" works."
    else
      warn "This QEMU lacks virtio-vsock-uds-pci (it lives on the unmerged QEMU branch 'vsock-uds')."
      warn "Set [vphone] vsock = \"vhost\" in macbox.toml and give the sandbox /dev/vhost-vsock."
    fi
  else
    warn "expected $qemu after the build phase; check the output above"
  fi
  cat <<EOF

Next:
  $PROG check --dir $VPHONE_DIR
  (cd $VPHONE_DIR && ./setup/setup.sh release)   # vphone-cli release bundle: ROMs + vphoned
  $PROG steps --dir $VPHONE_DIR
EOF
}

# --- check -------------------------------------------------------------------------------------
cmd_check() {
  parse_common "$@"
  local ok=1
  if [ -x "$VPHONE_DIR/tools/check-host.sh" ]; then
    info "vphone-linux tools/check-host.sh"
    (cd "$VPHONE_DIR" && ./tools/check-host.sh) || ok=0
  else
    warn "no vphone-linux checkout at $VPHONE_DIR (run: $PROG build)"
    ok=0
  fi
  info "macbox sandbox checks"
  if [ -c /dev/vhost-vsock ] && [ -r /dev/vhost-vsock ] && [ -w /dev/vhost-vsock ]; then
    echo "  /dev/vhost-vsock: usable (vsock = \"vhost\" possible)"
  else
    echo "  /dev/vhost-vsock: missing or not read/writable (use vsock = \"uds\" with a vsock-uds QEMU, or pass --device /dev/vhost-vsock)"
  fi
  if [ -e /dev/kvm ]; then
    echo "  /dev/kvm: present (KVM needs an Apple Silicon host with the linux-aurora-kvm kernel; TCG otherwise)"
  else
    echo "  /dev/kvm: absent (TCG only: 1-5 min to unlock, ~20 s cold app launch)"
  fi
  local shm
  shm="$(df -Pk /dev/shm 2>/dev/null | awk 'NR==2 { printf "%d", $4 / 1024 }')"
  echo "  /dev/shm free: ${shm:-unknown} MiB (GFX=1 needs at least the guest RAM, MEM)"
  local mmc
  mmc="$(cat /proc/sys/vm/max_map_count 2>/dev/null || echo unknown)"
  echo "  vm.max_map_count: $mmc (needs >= 1048576)"
  command -v qemu-img >/dev/null 2>&1 && echo "  qemu-img: $(command -v qemu-img)" \
    || echo "  qemu-img: missing (needed for the Disk.qcow2 overlay)"
  [ "$ok" = 1 ] || return 1
}

# --- steps -------------------------------------------------------------------------------------
cmd_steps() {
  parse_common "$@"
  cat <<EOF
Creating the vphone VM (manual path; vphone-linux docs/CREATE-ON-LINUX.md at $VPHONE_REF)
=====================================================================================

macbox does not download Apple firmware. You download the IPSWs yourself from Apple, accept
Apple's terms, and keep the resulting VM private: it contains Apple software.

0. Prerequisites (vphone-linux docs/SETUP.md steps 1-3)
   - Linux x86_64, 8+ threads, 16 GB RAM (32 recommended), a Vulkan GPU (lavapipe works headless),
     ~100 GB free on btrfs/XFS. Root (sudo) for a few steps. Ubuntu 25.04+/Debian 13+/Fedora/Arch.
   - One-time host settings (SETUP.md step 2):
       echo vhost_vsock | sudo tee /etc/modules-load.d/vhost-vsock.conf
       sudo modprobe vhost_vsock && sudo chmod 666 /dev/vhost-vsock
       echo 'vm.max_map_count = 1048576' | sudo tee /etc/sysctl.d/90-vphone.conf && sudo sysctl --system
   - Built tree:  $PROG build --dir $VPHONE_DIR
   - vphone-cli release bundle (open-source OpenAVB/OpenSEP ROMs + vphoned), SETUP.md step 3:
       (cd $VPHONE_DIR && ./setup/setup.sh release)
         -> ~/vphone-setup-work/vphone-release/app/VPhone.bundle/Contents/Resources
     tools/new-vm.sh reads OpenAVB/OpenAVB.bin and OpenSEP/OpenSEP.bin from the checkout by
     default: copy them there as SETUP.md step 3 shows, or set OPENAVB=... OPENSEP=... for step 2.
   - Linux vphone-cli:  (cd $VPHONE_DIR && linux-create/build.sh)
       VC=$VPHONE_DIR/linux-create/vphone-cli

1. Get the two IPSWs YOURSELF (CREATE-ON-LINUX.md section 2; tested pair):
     iPhone17,3_26.6.2_23G90_Restore.ipsw   (iOS 26.6.2, 11.3 GB)
     cloudOS 26.4 beta 23E5207q             (1.2 GB; the newest cloudOS with vphone600ap)
   Put them somewhere private, e.g. $VPHONE_DIR/ipsws/ (git-ignored there). Always pass LOCAL
   paths to the commands below: '-i' and '-c' also accept URLs, in which case vphone-cli downloads.

2. Empty bundle (section 1):
     cd $VPHONE_DIR && tools/new-vm.sh vms/myphone

3. USB helpers (section 2.2), leave running through step 6:
     sudo tools/usbmuxd-32k.sh              # main shell
     sudo tools/usbip-autoattach.sh         # second terminal

4. GPU driver + firmware (sections 2.3-2.4):
     tools/gpu-driver-from-cloudos.sh ipsws/<cloudOS>.ipsw drivers/
     \$VC fw prepare -l vms myphone -i ipsws/iPhone17,3_26.6.2_23G90_Restore.ipsw \\
        -c ipsws/<cloudOS>.ipsw --gpu-driver-bundle drivers/AppleParavirtGPUMetalIOGPUFamily.bundle
     \$VC fw patch -l vms myphone            # ALWAYS after fw prepare

5. Restore over USB/IP (section 3; erases Disk.img, ~25 min, keep 25 GB free):
     tools/dfu-up.sh vms/myphone runs/myphone-dfu
     VPHONE_RESTORE_TIMEOUT_SCALE=10 \$VC restore -l vms myphone -v
     tools/dfu-stop.sh vms/myphone

6. SSH ramdisk + CFW + first boot: follow CREATE-ON-LINUX.md sections 4-6 exactly
   (tools/ssh-ramdisk-stage.sh, restore-tree-mode.sh ssh, restore --boot-ramdisk,
   'sudo \$VC cfw install ...'). The first boot runs a data migration (~20 min, longer on slow hosts).

   Automated alternative: setup/create-vm.sh runs sections 1-6 with resumable state. It resolves
   firmware through vphone-cli's catalog and DOWNLOADS what is not already in its cache; set
   IPSW_PATH=<your local iOS IPSW> and read setup/create-vm.sh before using it.

7. Verify (SETUP.md step 5), then stop it again (macbox starts its own QEMU):
     setup/start-vm.sh $VPHONE_DIR/vms/myphone --no-window   # a VM folder path is accepted;
                                                           # polls GET /v1/health, then unlocks
     # or by hand:  GFX=1 WINDOW=0 ./run-vphone.sh vms/myphone
     #              tools/vphoned.sh POST /v1/rpc '{"method":"screen.unlock","params":{},"id":1}'
     setup/start-vm.sh --stop $VPHONE_DIR/vms/myphone        # vphoned system.shutdown

8. Prepare the bundle for macbox:
     $PROG overlay $VPHONE_DIR/vms/myphone        # Disk.qcow2 over Disk.img
   and point macbox.toml at it:
     [vphone]
     vphone_dir = "$VPHONE_DIR"
     vm_dir     = "$VPHONE_DIR/vms/myphone"
     vsock      = "vhost"   # or "uds" if your QEMU has virtio-vsock-uds-pci
     accel      = "tcg"
     snapshot   = ""        # until a "macbox-ready" snapshot exists (see step 9)

9. Optional "macbox-ready" snapshot:  $PROG snapshot $VPHONE_DIR/vms/myphone

Never boot two VMs on the same Disk.img (drives use file.locking=off; APFS corrupts).
EOF
}

# --- overlay -----------------------------------------------------------------------------------
cmd_overlay() {
  [ "$#" -eq 1 ] || die "usage: $PROG overlay VM_DIR"
  local vm="$1"
  [ -d "$vm" ] || die "not a directory: $vm"
  [ -f "$vm/Disk.img" ] || die "$vm/Disk.img not found (is this a vphone VM bundle?)"
  [ ! -e "$vm/Disk.qcow2" ] || die "$vm/Disk.qcow2 already exists; remove it first to start from Disk.img again"
  command -v qemu-img >/dev/null 2>&1 || die "qemu-img not found (Debian/Ubuntu: apt-get install qemu-utils)"
  # Best effort: run-vphone.sh passes "file=$VM/Disk.img" on QEMU's command line.
  if pgrep -f "file=$vm/Disk.img" >/dev/null 2>&1; then
    die "a QEMU process seems to be using $vm/Disk.img; stop the VM first"
  fi
  # Create from inside the bundle so the backing path is RELATIVE ("Disk.img"): the bundle can
  # then be mounted at another path (e.g. inside a container) without "Could not open backing
  # file" (vphone-ios-runner docs/05-pitfalls.md).
  info "qemu-img create -f qcow2 -F raw -b Disk.img Disk.qcow2   (in $vm)"
  (cd "$vm" && qemu-img create -q -f qcow2 -F raw -b Disk.img Disk.qcow2)
  (cd "$vm" && qemu-img info Disk.qcow2)
  cat <<EOF

run-vphone.sh now boots Disk.qcow2 as the root disk and keeps Disk.img read-only
(run-vphone.sh:51-60). Disk.img must not change while overlays reference it.
To discard all writes since the overlay was made: stop the VM, delete Disk.qcow2, run this again.
EOF
}

# --- snapshot ----------------------------------------------------------------------------------
cmd_snapshot() {
  local vm="${1:-<VM_DIR>}"
  cat <<EOF
The "macbox-ready" snapshot
===========================

Goal: a VM state that is booted, unlocked, setup-skipped and idle, so 'macbox boot' can restore
it instead of a 2-5 minute TCG cold boot. macbox's config defaults to [vphone] snapshot =
"macbox-ready" and restores it with QEMU's -loadvm on the qcow2 root disk.

Designed flow (UNVERIFIED on vphone-linux; read the caveats):
  1. $PROG overlay $vm    and set  snapshot = ""  in macbox.toml for now
  2. macbox boot                       # cold boot; waits for vphoned /v1/health, unlocks
  3. Prepare the guest: finish Setup Assistant (vphoned RPC setup.skip {force:true}), disable
     auto-lock, install the apps you always need, let the first-boot migration finish.
  4. macbox snapshot save macbox-ready # QMP: human-monitor-command "savevm macbox-ready"
  5. Set  snapshot = "macbox-ready"  again; from now on 'macbox boot' starts QEMU with
     -loadvm macbox-ready

Caveats (why this may not work as-is):
  - QEMU savevm uses the migration machinery. vphone-ios-runner reports that QEMU's own
    migration is "not an option" because the paravirtual GPU's state lives in reims-vgpu and
    blocks it (vphone-ios-runner docs/07-limits-and-next-steps.md, "VM snapshot").
  - savevm also needs every writable drive to support snapshots. run-vphone.sh attaches
    nvram.bin (pflash and aux-pci) and SEPStorage as writable RAW drives, which cannot hold
    internal snapshots, so savevm is expected to refuse unless those drives are changed.
  - vphone-linux has no savevm/loadvm tooling at all (docs/research/vphone-linux.md "Snapshots").
  - macbox-vphone passes '-loadvm <snapshot>' whenever Disk.qcow2 exists and [vphone] snapshot
    is non-empty. QEMU refuses to start if that snapshot does not exist in Disk.qcow2. So until
    step 4 has succeeded, set  snapshot = ""  in macbox.toml (an empty name disables -loadvm).

Working alternatives today:
  a) Stopped-state copy ("macbox-clean", disk only, no RAM state). With the VM shut down cleanly
     (vphoned RPC system.shutdown {force:true}):
       cd $vm && mkdir -p ../macbox-clean && cp --reflink=auto Disk.qcow2 nvram.bin SEPStorage ../macbox-clean/
     Restore: stop the VM, copy the three files back, cold boot. Saves the setup work, not the
     boot time. (Equivalent to vphone-cli's own stopped-state snapshots.)
  b) CRIU checkpoint of the whole QEMU process (restores in ~3 s with WDA ready). Needs a patched
     QEMU (VPHONE_VSOCK_DETACH) and CRIU on the host: see vphone-ios-runner ci/vphone-snapshot.sh
     and docs/05-pitfalls.md "Snapshots (CRIU)". Not integrated into macbox yet.

Keep every snapshot private: it contains Apple software.
EOF
}

# --- main --------------------------------------------------------------------------------------
[ "$#" -ge 1 ] || { usage >&2; exit 2; }
cmd="$1"
shift
case "$cmd" in
  build) cmd_build "$@" ;;
  check) cmd_check "$@" ;;
  steps) cmd_steps "$@" ;;
  overlay) cmd_overlay "$@" ;;
  snapshot) cmd_snapshot "$@" ;;
  -h|--help|help) usage ;;
  *) usage >&2; die "unknown command: $cmd" ;;
esac
