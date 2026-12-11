//! Preflight for a real iOS VM (`macbox vphone check|create|boot`).
//!
//! Two different jobs need two different hosts, and this module says which one the current
//! host can do:
//!
//! - **Run** a finished VM bundle: vphone-linux's QEMU with the `vresearch101` machine, a vsock
//!   transport that works here (`/dev/vhost-vsock`, or a QEMU device that needs no kernel
//!   module), `/dev/shm` at least as large as the guest RAM, `vm.max_map_count` >= 1048576, and
//!   a Vulkan ICD for the paravirtual GPU (lavapipe works headless).
//! - **Create** a VM from the user's own IPSWs (vphone-linux `docs/CREATE-ON-LINUX.md`): the
//!   restore goes over USB/IP (`usbip attach` needs the `vhci_hcd` kernel driver), the firmware
//!   and CFW steps mount APFS with the `linux-apfs-rw` kernel module and use FUSE (sshfs), and
//!   several steps need root. Sandboxes whose kernel cannot load modules (E2B: no
//!   `/proc/modules`, no `/lib/modules`, `CONFIG_VHOST_VSOCK` unset; see
//!   research/real-iphone/REPORT.md) can run a bundle but cannot create one.
//!
//! macbox never downloads Apple firmware. [`validate_ipsw`] refuses URLs (vphone-cli's `-i`/`-c`
//! and `setup/create-vm.sh` would download them) and only accepts local files.
//!
//! Everything that interprets facts is pure ([`run_checks`], [`create_checks`],
//! [`parse_machines`], [`parse_vsock_devices`], [`validate_ipsw`], [`create_plan`]); only
//! [`detect`] touches the host.

use std::path::{Path, PathBuf};
use std::process::Command;

use macbox_core::{Error, Result, VphoneConfig, VsockMode};
use serde::Serialize;

/// `vm.max_map_count` vphone-linux asks for (docs/SETUP.md step 2; reims-vgpu maps guest
/// memory in many pieces).
pub const MAX_MAP_COUNT_REQUIRED: u64 = 1_048_576;

/// The IPSW pair vphone-linux tested end to end (docs/CREATE-ON-LINUX.md section 2: "ls -l
/// ipsws/ # 11254382122 and 1199454323 bytes").
pub const KNOWN_IPSWS: &[KnownIpsw] = &[
    KnownIpsw {
        kind: IpswKind::Ios,
        name: "iPhone17,3_26.6.2_23G90_Restore.ipsw",
        bytes: 11_254_382_122,
    },
    KnownIpsw {
        kind: IpswKind::CloudOs,
        name: "cloudOS 26.4 beta 23E5207q",
        bytes: 1_199_454_323,
    },
];

/// Which of the two firmware files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IpswKind {
    /// The iPhone restore IPSW (`-i`).
    Ios,
    /// The cloudOS IPSW that carries the vphone600ap firmware and the GPU driver (`-c`).
    #[serde(rename = "cloudos")]
    CloudOs,
}

impl IpswKind {
    fn label(self) -> &'static str {
        match self {
            IpswKind::Ios => "iOS IPSW",
            IpswKind::CloudOs => "cloudOS IPSW",
        }
    }
}

/// A firmware file vphone-linux was tested with.
#[derive(Debug, Clone, Copy)]
pub struct KnownIpsw {
    pub kind: IpswKind,
    pub name: &'static str,
    pub bytes: u64,
}

/// A user-supplied IPSW that passed [`validate_ipsw`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IpswInfo {
    pub kind: IpswKind,
    pub path: PathBuf,
    pub bytes: u64,
    /// The tested file this one matches by size, if any.
    pub matches_tested: Option<&'static str>,
    pub warnings: Vec<String>,
}

/// Severity of one preflight line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

/// One preflight line.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PrepCheck {
    pub name: &'static str,
    pub level: Level,
    pub detail: String,
    /// What to do about it (empty when ok).
    pub hint: String,
}

impl PrepCheck {
    fn new(
        name: &'static str,
        level: Level,
        detail: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            name,
            level,
            detail: detail.into(),
            hint: hint.into(),
        }
    }
}

/// vsock devices a QEMU binary offers (`-device help`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct VsockDevices {
    /// `vhost-vsock-pci`: needs `/dev/vhost-vsock` on the host (`VSOCK=vhost`).
    pub vhost_vsock_pci: bool,
    /// `virtio-vsock-uds-pci`: QEMU's own hybrid vsock (`VSOCK=uds`, vphone's unmerged
    /// `vsock-uds` branch).
    pub uds_pci: bool,
    /// `vhost-user-vsock-pci`: vsock served by a userspace backend such as rust-vmm's
    /// `vhost-device-vsock` (no kernel module; needs shared guest RAM).
    pub vhost_user_vsock_pci: bool,
}

/// Facts gathered by [`detect`].
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PrepFacts {
    pub os: String,
    pub arch: String,
    /// The QEMU binary probed (vphone_dir/qemu/build/qemu-system-aarch64 or `$QEMU`).
    pub qemu: Option<PathBuf>,
    /// `qemu -machine help` lists `vresearch101`; `None` when QEMU could not be run.
    pub has_vresearch101: Option<bool>,
    /// `qemu -device help`; `None` when QEMU could not be run.
    pub vsock_devices: Option<VsockDevices>,
    /// `/dev/vhost-vsock` readable and writable.
    pub dev_vhost_vsock: bool,
    /// `vhost-device-vsock` on PATH (userspace vsock backend).
    pub vhost_device_vsock: Option<PathBuf>,
    /// `/proc/sys/vm/max_map_count`.
    pub max_map_count: Option<u64>,
    /// Free MiB on `/dev/shm`.
    pub shm_free_mb: Option<u64>,
    /// `/proc/modules` exists (the kernel can load modules).
    pub modules_loadable: bool,
    /// The `vhci_hcd` USB/IP driver is present (built in or loaded).
    pub vhci_hcd: bool,
    /// `apfs` is in `/proc/filesystems` or `linux-apfs-rw` can be found.
    pub apfs: bool,
    /// `/dev/fuse` exists.
    pub fuse: bool,
    /// `/dev/kvm` exists.
    pub dev_kvm: bool,
    /// The Vulkan ICD files found (`$VK_DRIVER_FILES` or the usual icd.d directories).
    pub vulkan_icds: Vec<String>,
    /// `$VK_DRIVER_FILES` (or `$VK_ICD_FILENAMES`) is set.
    pub vk_driver_files_set: bool,
}

/// Does `qemu -machine help` output list the `vresearch101` machine?
pub fn parse_machines(help: &str) -> bool {
    help.lines()
        .any(|l| l.split_whitespace().next() == Some("vresearch101"))
}

/// Which vsock devices does `qemu -device help` output list? QEMU prints
/// `name "vhost-vsock-pci", bus PCI, ...`.
pub fn parse_vsock_devices(help: &str) -> VsockDevices {
    let has = |n: &str| help.contains(&format!("\"{n}\""));
    VsockDevices {
        vhost_vsock_pci: has("vhost-vsock-pci"),
        uds_pci: has("virtio-vsock-uds-pci"),
        vhost_user_vsock_pci: has("vhost-user-vsock-pci"),
    }
}

/// Checks for **running** a VM bundle with `cfg`.
pub fn run_checks(cfg: &VphoneConfig, f: &PrepFacts) -> Vec<PrepCheck> {
    let mut out = Vec::new();
    if f.os != "linux" {
        out.push(PrepCheck::new(
            "host os",
            Level::Fail,
            format!("{} {}", f.os, f.arch),
            "vphone-linux runs on Linux only (x86_64 under TCG, or Apple Silicon Linux with KVM)",
        ));
    }
    match (&f.qemu, f.has_vresearch101) {
        (_, Some(true)) => out.push(PrepCheck::new(
            "qemu vresearch101",
            Level::Ok,
            format!("{}", f.qemu.as_deref().unwrap_or(Path::new("?")).display()),
            "",
        )),
        (Some(q), Some(false)) => out.push(PrepCheck::new(
            "qemu vresearch101",
            Level::Fail,
            format!("{} has no vresearch101 machine", q.display()),
            "build vphone-linux's QEMU fork: research/real-iphone/scripts/build-vphone-qemu.sh",
        )),
        _ => out.push(PrepCheck::new(
            "qemu vresearch101",
            Level::Fail,
            "vphone-linux QEMU not found or not runnable",
            format!(
                "build it into {} (research/real-iphone/scripts/build-vphone-qemu.sh) or set $QEMU",
                cfg.vphone_dir.display()
            ),
        )),
    }
    out.push(vsock_check(cfg, f));
    let need = u64::from(cfg.memory_mb);
    if cfg.gfx {
        match f.shm_free_mb {
            Some(shm) if shm >= need => out.push(PrepCheck::new(
                "/dev/shm",
                Level::Ok,
                format!("{shm} MiB free, guest RAM {need} MiB"),
                "",
            )),
            Some(shm) => out.push(PrepCheck::new(
                "/dev/shm",
                Level::Fail,
                format!("{shm} MiB free, guest RAM needs {need} MiB (GFX=1 puts guest RAM there)"),
                format!("sudo mount -o remount,size={}M /dev/shm", need + 512),
            )),
            None => out.push(PrepCheck::new(
                "/dev/shm",
                Level::Warn,
                "free space unknown",
                "",
            )),
        }
        if f.vulkan_icds.is_empty() {
            out.push(PrepCheck::new(
                "vulkan icd",
                Level::Fail,
                "no Vulkan ICD found",
                "install mesa-vulkan-drivers (lavapipe) and set VK_DRIVER_FILES; vphone-ios-runner pins Mesa 26.0.8 because 26.2.4 crashed QEMU after unlock",
            ));
        } else if !f.vk_driver_files_set {
            out.push(PrepCheck::new(
                "vulkan icd",
                Level::Warn,
                format!("VK_DRIVER_FILES unset; the system ICDs would be used: {}", f.vulkan_icds.join(", ")),
                "set VK_DRIVER_FILES to a pinned lavapipe (macbox-vphone template: \
                 /opt/lvp-26.0.8/lvp_icd.json); vphone-ios-runner saw Mesa 26.2.4 crash QEMU after unlock",
            ));
        } else {
            out.push(PrepCheck::new(
                "vulkan icd",
                Level::Ok,
                f.vulkan_icds.join(", "),
                "",
            ));
        }
    }
    match f.max_map_count {
        Some(n) if n >= MAX_MAP_COUNT_REQUIRED => out.push(PrepCheck::new(
            "vm.max_map_count",
            Level::Ok,
            n.to_string(),
            "",
        )),
        Some(n) => out.push(PrepCheck::new(
            "vm.max_map_count",
            Level::Warn,
            format!("{n} (vphone-linux asks for {MAX_MAP_COUNT_REQUIRED})"),
            format!("sudo sysctl -w vm.max_map_count={MAX_MAP_COUNT_REQUIRED}"),
        )),
        None => out.push(PrepCheck::new(
            "vm.max_map_count",
            Level::Warn,
            "unknown",
            "",
        )),
    }
    out
}

/// No vsock transport works with this QEMU on this host.
fn no_transport_hint(f: &PrepFacts) -> String {
    if f.modules_loadable {
        "`sudo modprobe vhost_vsock`, grant access to /dev/vhost-vsock and set vsock = \"vhost\""
            .into()
    } else {
        "this kernel has no vhost-vsock and cannot load it, and this QEMU has no userspace vsock \
         device (virtio-vsock-uds-pci or vhost-user-vsock-pci): vphoned is unreachable here; \
         only QMP screen and input work. See research/real-iphone/REPORT.md section 3"
            .into()
    }
}

fn vsock_check(cfg: &VphoneConfig, f: &PrepFacts) -> PrepCheck {
    let devs = f.vsock_devices.unwrap_or_default();
    match cfg.vsock {
        VsockMode::Vhost if f.dev_vhost_vsock && devs.vhost_vsock_pci => {
            PrepCheck::new("vsock", Level::Ok, "vhost: /dev/vhost-vsock usable", "")
        }
        VsockMode::Vhost => {
            let alt = if devs.uds_pci {
                "set [vphone] vsock = \"uds\" (this QEMU has virtio-vsock-uds-pci)".to_string()
            } else if devs.vhost_user_vsock_pci {
                "no kernel vhost-vsock here: serve vsock from userspace with vhost-device-vsock \
                 and -device vhost-user-vsock-pci (research/real-iphone/REPORT.md)"
                    .to_string()
            } else {
                no_transport_hint(f)
            };
            PrepCheck::new(
                "vsock",
                Level::Fail,
                "vsock = \"vhost\" but /dev/vhost-vsock is not usable".to_string(),
                alt,
            )
        }
        VsockMode::Uds if devs.uds_pci => {
            PrepCheck::new("vsock", Level::Ok, "uds: QEMU has virtio-vsock-uds-pci", "")
        }
        VsockMode::Uds => {
            let hint = if f.dev_vhost_vsock && devs.vhost_vsock_pci {
                "set [vphone] vsock = \"vhost\" (/dev/vhost-vsock is usable here)".to_string()
            } else if devs.vhost_user_vsock_pci {
                let have = if f.vhost_device_vsock.is_some() {
                    "vhost-device-vsock is installed"
                } else {
                    "install vhost-device-vsock (cargo install vhost-device-vsock)"
                };
                format!(
                    "this QEMU lacks virtio-vsock-uds-pci; {have} and pass -chardev/-device \
                     vhost-user-vsock-pci through extra_qemu_args (research/real-iphone/REPORT.md)"
                )
            } else {
                no_transport_hint(f)
            };
            PrepCheck::new(
                "vsock",
                Level::Fail,
                "vsock = \"uds\" but this QEMU has no virtio-vsock-uds-pci",
                hint,
            )
        }
    }
}

/// Checks for **creating** a VM from IPSWs on this host (docs/CREATE-ON-LINUX.md).
pub fn create_checks(f: &PrepFacts) -> Vec<PrepCheck> {
    let mut out = Vec::new();
    let kernel_hint = "create the VM on a Linux machine whose kernel loads modules (a normal \
        cloud VM or PC with Ubuntu 25.04+/Debian 13+/Fedora, or WSL2), or on a Mac with \
        vphone-cli, then upload the finished bundle privately (research/real-iphone/REPORT.md)";
    out.push(if f.modules_loadable {
        PrepCheck::new("kernel modules", Level::Ok, "loadable", "")
    } else {
        PrepCheck::new(
            "kernel modules",
            Level::Fail,
            "this kernel cannot load modules (no /proc/modules)",
            kernel_hint,
        )
    });
    out.push(if f.vhci_hcd {
        PrepCheck::new("usb/ip vhci_hcd", Level::Ok, "present", "")
    } else {
        PrepCheck::new(
            "usb/ip vhci_hcd",
            if f.modules_loadable {
                Level::Warn
            } else {
                Level::Fail
            },
            "the restore attaches the guest's USB device with `usbip attach`, which needs vhci_hcd",
            if f.modules_loadable {
                "sudo modprobe vhci-hcd".to_string()
            } else {
                kernel_hint.to_string()
            },
        )
    });
    out.push(if f.apfs {
        PrepCheck::new("apfs (linux-apfs-rw)", Level::Ok, "present", "")
    } else {
        PrepCheck::new(
            "apfs (linux-apfs-rw)",
            if f.modules_loadable {
                Level::Warn
            } else {
                Level::Fail
            },
            "fw patch, the SSH ramdisk rebuild and cfw install mount APFS with linux-apfs-rw",
            if f.modules_loadable {
                "vphone-linux setup/setup.sh build compiles it for the running kernel".to_string()
            } else {
                kernel_hint.to_string()
            },
        )
    });
    out.push(if f.fuse {
        PrepCheck::new("fuse", Level::Ok, "/dev/fuse present", "")
    } else {
        PrepCheck::new(
            "fuse",
            Level::Fail,
            "no /dev/fuse (cfw install mounts the guest with sshfs)",
            "use a host with FUSE",
        )
    });
    out
}

/// Validate one user-supplied IPSW: a local regular file (never a URL), non-empty, with a
/// `.ipsw` name or a size matching a tested file. A size that matches no tested file is a
/// warning, not an error: other iOS versions may work but were not tested by vphone-linux.
pub fn validate_ipsw(kind: IpswKind, arg: &str) -> Result<IpswInfo> {
    let lower = arg.to_ascii_lowercase();
    if lower.contains("://") || lower.starts_with("www.") {
        return Err(Error::Config(format!(
            "{} must be a local file, not a URL ({arg}): macbox never downloads Apple firmware. \
             Download it from Apple yourself, accept Apple's terms, then pass the local path",
            kind.label()
        )));
    }
    let path = PathBuf::from(arg);
    let meta = std::fs::metadata(&path)
        .map_err(|e| Error::Config(format!("{} {}: {e}", kind.label(), path.display())))?;
    if !meta.is_file() {
        return Err(Error::Config(format!(
            "{} {} is not a regular file",
            kind.label(),
            path.display()
        )));
    }
    let bytes = meta.len();
    if bytes == 0 {
        return Err(Error::Config(format!(
            "{} {} is empty",
            kind.label(),
            path.display()
        )));
    }
    Ok(ipsw_info(kind, path, bytes))
}

/// The pure part of [`validate_ipsw`]: compare a size with the tested files.
pub fn ipsw_info(kind: IpswKind, path: PathBuf, bytes: u64) -> IpswInfo {
    let mut warnings = Vec::new();
    let tested = KNOWN_IPSWS.iter().find(|k| k.kind == kind);
    let matches_tested = tested.filter(|k| k.bytes == bytes).map(|k| k.name);
    if matches_tested.is_none() {
        if let Some(k) = tested {
            warnings.push(format!(
                "{} is {bytes} bytes; the tested {} ({}) is {} bytes. Other versions may work \
                 but were not tested; a partial download also shows up here",
                path.display(),
                kind.label(),
                k.name,
                k.bytes
            ));
        }
    }
    if kind == IpswKind::Ios && bytes < 4 << 30 {
        warnings.push(format!(
            "{} is under 4 GiB (the iOS IPSW is about 11 GB); is this the cloudOS file passed as the iOS IPSW?",
            path.display()
        ));
    }
    IpswInfo {
        kind,
        path,
        bytes,
        matches_tested,
        warnings,
    }
}

/// One step of the CREATE-ON-LINUX flow.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanStep {
    /// Section of vphone-linux docs/CREATE-ON-LINUX.md.
    pub section: &'static str,
    pub what: &'static str,
    /// Shell commands, run from the vphone-linux checkout.
    pub commands: Vec<String>,
    /// Needs root.
    pub root: bool,
}

/// Single-quote for a POSIX shell.
fn sq(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The manual CREATE-ON-LINUX flow (vphone-linux 5c4e0ec, docs/CREATE-ON-LINUX.md sections
/// 1-6) for VM `name` in library `vms`, with the user's local IPSWs. Paths are quoted; the
/// IPSWs are always passed as local paths so vphone-cli never downloads.
pub fn create_plan(vms: &str, name: &str, ios: &IpswInfo, cloudos: &IpswInfo) -> Vec<PlanStep> {
    let vm = format!("{vms}/{name}");
    let (qvms, qname, qvm) = (sq(vms), sq(name), sq(&vm));
    let (qi, qc) = (
        sq(&ios.path.to_string_lossy()),
        sq(&cloudos.path.to_string_lossy()),
    );
    let vc = "\"$VC\"";
    vec![
        PlanStep {
            section: "1",
            what: "empty VM bundle (OpenAVB/OpenSEP ROMs from vphone-cli's release, setup.sh release)",
            commands: vec![
                "VC=\"$PWD/linux-create/vphone-cli\"".into(),
                format!("tools/new-vm.sh {qvm}"),
            ],
            root: false,
        },
        PlanStep {
            section: "2.2",
            what: "USB helpers; keep both running through step 5 (second one in its own terminal)",
            commands: vec![
                "sudo tools/usbmuxd-32k.sh".into(),
                "sudo tools/usbip-autoattach.sh   # separate terminal".into(),
            ],
            root: true,
        },
        PlanStep {
            section: "2.3",
            what: "GPU driver from a stock cloudOS restore (~20 min, once per host)",
            commands: vec![format!("tools/gpu-driver-from-cloudos.sh {qc} drivers/")],
            root: false,
        },
        PlanStep {
            section: "2.4",
            what: "merge and patch the firmware (always fw patch after fw prepare)",
            commands: vec![
                format!(
                    "{vc} fw prepare -l {qvms} {qname} -i {qi} -c {qc} --gpu-driver-bundle drivers/AppleParavirtGPUMetalIOGPUFamily.bundle"
                ),
                format!("{vc} fw patch -l {qvms} {qname}"),
            ],
            root: false,
        },
        PlanStep {
            section: "3",
            what: "restore over USB/IP (erases Disk.img, ~25 min, keep 25 GB free)",
            commands: vec![
                format!("tools/dfu-up.sh {qvm} runs/{name}-dfu"),
                format!("VPHONE_RESTORE_TIMEOUT_SCALE=10 {vc} restore -l {qvms} {qname} -v"),
                format!("tools/dfu-stop.sh {qvm}"),
            ],
            root: false,
        },
        PlanStep {
            section: "4",
            what: "SSH ramdisk (Ctrl-C the restore once it waits for lockdownd; the ramdisk stays up)",
            commands: vec![
                "tools/ssh-ramdisk-stage.sh".into(),
                format!("bash tools/ssh-ramdisk-rebuild-signed.sh {qvms} {qname}"),
                format!("tools/restore-tree-mode.sh {qvms} {qname} ssh"),
                format!("python3 tools/nvram-autoboot.py {qvm}/nvram.bin --auto-boot false"),
                format!("tools/dfu-up.sh {qvm} runs/{name}-sshrd"),
                format!(
                    "VPHONE_RESTORE_TIMEOUT_SCALE=10 VPHONE_RESTORE_BOOT_ARGS_EXTRA=serial=3 {vc} restore -l {qvms} {qname} --boot-ramdisk -v"
                ),
                "tools/ssh-ramdisk.sh '/bin/bash /usr/bin/mount_filesystems; /sbin/mount'".into(),
            ],
            root: true,
        },
        PlanStep {
            section: "5",
            what: "install the CFW (vphoned, launchd hook; ~16 min)",
            commands: vec![format!(
                "sudo {vc} cfw install -l {qvms} {qname} --work-parent /var/tmp --keep-artifacts"
            )],
            root: true,
        },
        PlanStep {
            section: "6",
            what: "finish: unmount, snapshot flip, auto-boot on, keep a pristine copy",
            commands: vec![
                "tools/ssh-ramdisk.sh 'sync; /sbin/umount /mnt2; /sbin/umount /mnt6; /sbin/umount /mnt1; sync'".into(),
                format!("tools/dfu-stop.sh {qvm}"),
                format!("{vc} fw snapshot-flip -l {qvms} {qname}"),
                format!("python3 tools/nvram-autoboot.py {qvm}/nvram.bin --auto-boot true"),
                format!("tools/restore-tree-mode.sh {qvms} {qname} full"),
                format!("cp -a --reflink=auto {qvm} {}", sq(&format!("{vm}.pristine"))),
            ],
            root: false,
        },
    ]
}

/// Render [`create_plan`] as a shell script (`set -euo pipefail`, one comment per step).
pub fn plan_script(steps: &[PlanStep]) -> String {
    let mut s = String::from(
        "#!/usr/bin/env bash\n# vphone VM creation plan (vphone-linux docs/CREATE-ON-LINUX.md), \
         generated by `macbox vphone create`.\n# Run from the vphone-linux checkout on a Linux \
         host that can load kernel modules.\n# Steps 2.2 and 4 are interactive: read each \
         section before running it.\n# The VM contains Apple software: keep it private.\nset -euo pipefail\n",
    );
    for st in steps {
        s.push_str(&format!(
            "\n# --- {} {}{}\n",
            st.section,
            st.what,
            if st.root { " [root]" } else { "" }
        ));
        for c in &st.commands {
            s.push_str(c);
            s.push('\n');
        }
    }
    s
}

/// Probe the host (impure). Never fails.
pub fn detect(cfg: &VphoneConfig) -> PrepFacts {
    let qemu = std::env::var_os("QEMU")
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.vphone_dir.join("qemu/build/qemu-system-aarch64"));
    let run = |arg: &str| -> Option<String> {
        let out = Command::new(&qemu).args([arg, "help"]).output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let machines = run("-machine");
    let devices = run("-device");
    let filesystems = std::fs::read_to_string("/proc/filesystems").unwrap_or_default();
    PrepFacts {
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        has_vresearch101: machines.as_deref().map(parse_machines),
        vsock_devices: devices.as_deref().map(parse_vsock_devices),
        qemu: qemu.exists().then_some(qemu.clone()),
        dev_vhost_vsock: crate::caps::detect(cfg).vhost_vsock,
        vhost_device_vsock: crate::criu::find_in_path("vhost-device-vsock"),
        max_map_count: std::fs::read_to_string("/proc/sys/vm/max_map_count")
            .ok()
            .and_then(|s| s.trim().parse().ok()),
        shm_free_mb: crate::caps::free_bytes(Path::new("/dev/shm")).map(|b| b / (1024 * 1024)),
        modules_loadable: Path::new("/proc/modules").exists(),
        vhci_hcd: Path::new("/sys/bus/platform/drivers/vhci_hcd").exists()
            || Path::new("/sys/devices/platform/vhci_hcd.0").exists(),
        apfs: filesystems
            .lines()
            .any(|l| l.split_whitespace().last() == Some("apfs"))
            || Path::new("/sys/module/apfs").exists(),
        fuse: Path::new("/dev/fuse").exists(),
        dev_kvm: Path::new("/dev/kvm").exists(),
        vulkan_icds: vulkan_icds(),
        vk_driver_files_set: std::env::var_os("VK_DRIVER_FILES").is_some()
            || std::env::var_os("VK_ICD_FILENAMES").is_some(),
    }
}

fn vulkan_icds() -> Vec<String> {
    if let Some(v) =
        std::env::var_os("VK_DRIVER_FILES").or_else(|| std::env::var_os("VK_ICD_FILENAMES"))
    {
        return std::env::split_paths(&v)
            .filter(|p| p.exists())
            .map(|p| p.display().to_string())
            .collect();
    }
    let mut out = Vec::new();
    for dir in ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d"] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                out.push(e.path().display().to_string());
            }
        }
    }
    out.sort();
    out
}

/// True when no check failed.
pub fn all_ok(checks: &[PrepCheck]) -> bool {
    checks.iter().all(|c| c.level != Level::Fail)
}

/// Text rendering, one line per check (`[ ok ]`, `[warn]`, `[FAIL]`).
pub fn render(title: &str, checks: &[PrepCheck]) -> String {
    let mut s = format!("{title}:\n");
    for c in checks {
        let tag = match c.level {
            Level::Ok => " ok ",
            Level::Warn => "warn",
            Level::Fail => "FAIL",
        };
        s.push_str(&format!("[{tag}] {}: {}\n", c.name, c.detail));
        if !c.hint.is_empty() {
            s.push_str(&format!("       hint: {}\n", c.hint));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The probe result of an E2B sandbox (research/real-iphone/REPORT.md section 2) with the
    /// pinned QEMU built.
    fn e2b() -> PrepFacts {
        PrepFacts {
            os: "linux".into(),
            arch: "x86_64".into(),
            qemu: Some("/opt/vphone-linux/qemu/build/qemu-system-aarch64".into()),
            has_vresearch101: Some(true),
            // What the pinned fork's `-device help` lists [RAN]: kernel vhost only.
            vsock_devices: Some(VsockDevices {
                vhost_vsock_pci: true,
                uds_pci: false,
                vhost_user_vsock_pci: false,
            }),
            dev_vhost_vsock: false,
            vhost_device_vsock: None,
            max_map_count: Some(65530),
            shm_free_mb: Some(3900),
            modules_loadable: false,
            vhci_hcd: false,
            apfs: false,
            fuse: true,
            dev_kvm: false,
            vulkan_icds: vec!["/opt/lvp-26.0.8/lvp_icd.json".into()],
            vk_driver_files_set: true,
        }
    }

    fn cfg(vsock: VsockMode, mem: u32) -> VphoneConfig {
        VphoneConfig {
            vsock,
            memory_mb: mem,
            gfx: true,
            ..VphoneConfig::default()
        }
    }

    fn find<'a>(c: &'a [PrepCheck], name: &str) -> &'a PrepCheck {
        c.iter().find(|x| x.name == name).unwrap()
    }

    #[test]
    fn machine_help_parsing() {
        let help = "Supported machines are:\nvirt                 QEMU 10.2 ARM Virtual Machine (alias of virt-10.2)\nvresearch101         Apple vresearch101 (vphone600ap)\n";
        assert!(parse_machines(help));
        assert!(!parse_machines("virt  QEMU\nvresearch1010 x\n"));
        assert!(!parse_machines("vresearch101x foo"));
    }

    #[test]
    fn device_help_parsing() {
        let help = "name \"vhost-vsock-pci\", bus PCI\nname \"vhost-user-vsock-pci\", bus PCI\n";
        assert_eq!(
            parse_vsock_devices(help),
            VsockDevices {
                vhost_vsock_pci: true,
                uds_pci: false,
                vhost_user_vsock_pci: true
            }
        );
        assert!(parse_vsock_devices("name \"virtio-vsock-uds-pci\", bus PCI").uds_pci);
        // `vhost-vsock-pci-non-transitional` must not count as `vhost-vsock-pci`.
        assert!(!parse_vsock_devices("name \"vhost-vsock-pci-non-transitional\"").vhost_vsock_pci);
    }

    #[test]
    fn e2b_cannot_create() {
        let c = create_checks(&e2b());
        assert!(!all_ok(&c));
        assert_eq!(find(&c, "kernel modules").level, Level::Fail);
        assert_eq!(find(&c, "usb/ip vhci_hcd").level, Level::Fail);
        assert_eq!(find(&c, "apfs (linux-apfs-rw)").level, Level::Fail);
        assert_eq!(find(&c, "fuse").level, Level::Ok);
        assert!(find(&c, "usb/ip vhci_hcd")
            .hint
            .contains("upload the finished bundle"));
    }

    #[test]
    fn module_host_can_create_with_modprobe() {
        let f = PrepFacts {
            modules_loadable: true,
            ..e2b()
        };
        let c = create_checks(&f);
        assert!(all_ok(&c));
        assert_eq!(find(&c, "usb/ip vhci_hcd").level, Level::Warn);
        assert!(find(&c, "usb/ip vhci_hcd").hint.contains("modprobe"));
    }

    #[test]
    fn e2b_run_checks_say_vphoned_is_unreachable_and_shm() {
        let c = run_checks(&cfg(VsockMode::Uds, 4096), &e2b());
        let v = find(&c, "vsock");
        assert_eq!(v.level, Level::Fail);
        assert!(v.hint.contains("vphoned is unreachable"), "{}", v.hint);
        assert!(!v.hint.contains("modprobe"), "{}", v.hint);
        let shm = find(&c, "/dev/shm");
        assert_eq!(shm.level, Level::Fail);
        assert!(shm.hint.contains("size=4608M"));
        assert_eq!(find(&c, "vm.max_map_count").level, Level::Warn);
        assert_eq!(find(&c, "qemu vresearch101").level, Level::Ok);
        assert_eq!(find(&c, "vulkan icd").level, Level::Ok);

        let vh = run_checks(&cfg(VsockMode::Vhost, 2048), &e2b());
        assert_eq!(find(&vh, "vsock").level, Level::Fail);
        assert!(find(&vh, "vsock").hint.contains("unreachable"));
        assert_eq!(find(&vh, "/dev/shm").level, Level::Ok);

        // A host that can load modules gets the modprobe hint instead.
        let m = PrepFacts {
            modules_loadable: true,
            ..e2b()
        };
        assert!(find(&run_checks(&cfg(VsockMode::Uds, 1024), &m), "vsock")
            .hint
            .contains("modprobe"));
    }

    #[test]
    fn hypothetical_vhost_user_fork_points_at_vhost_device_vsock() {
        // Not the pinned fork (it removed vhost-user, REPORT.md section 3): a rebuilt one.
        let f = PrepFacts {
            vsock_devices: Some(VsockDevices {
                vhost_vsock_pci: true,
                uds_pci: false,
                vhost_user_vsock_pci: true,
            }),
            ..e2b()
        };
        let v = run_checks(&cfg(VsockMode::Uds, 1024), &f);
        let h = &find(&v, "vsock").hint;
        assert!(
            h.contains("vhost-device-vsock") && h.contains("cargo install"),
            "{h}"
        );
        let v2 = run_checks(&cfg(VsockMode::Vhost, 1024), &f);
        assert!(find(&v2, "vsock").hint.contains("vhost-device-vsock"));
    }

    #[test]
    fn system_mesa_without_vk_driver_files_warns() {
        let f = PrepFacts {
            vulkan_icds: vec!["/usr/share/vulkan/icd.d/lvp_icd.json".into()],
            vk_driver_files_set: false,
            ..e2b()
        };
        let c = run_checks(&cfg(VsockMode::Vhost, 1024), &f);
        let i = find(&c, "vulkan icd");
        assert_eq!(i.level, Level::Warn);
        assert!(i.hint.contains("26.0.8"));
    }

    #[test]
    fn good_host_passes() {
        let f = PrepFacts {
            dev_vhost_vsock: true,
            max_map_count: Some(MAX_MAP_COUNT_REQUIRED),
            shm_free_mb: Some(16_000),
            ..e2b()
        };
        let c = run_checks(&cfg(VsockMode::Vhost, 8192), &f);
        assert!(all_ok(&c), "{c:?}");
        assert!(c.iter().all(|x| x.level == Level::Ok), "{c:?}");
        let uds = PrepFacts {
            vsock_devices: Some(VsockDevices {
                uds_pci: true,
                ..VsockDevices::default()
            }),
            ..f
        };
        assert_eq!(
            find(&run_checks(&cfg(VsockMode::Uds, 8192), &uds), "vsock").level,
            Level::Ok
        );
    }

    #[test]
    fn missing_qemu_and_icd_fail() {
        let f = PrepFacts {
            qemu: None,
            has_vresearch101: None,
            vsock_devices: None,
            vulkan_icds: vec![],
            ..e2b()
        };
        let c = run_checks(&cfg(VsockMode::Vhost, 1024), &f);
        assert_eq!(find(&c, "qemu vresearch101").level, Level::Fail);
        assert_eq!(find(&c, "vulkan icd").level, Level::Fail);
        let mac = PrepFacts {
            os: "macos".into(),
            ..f
        };
        assert_eq!(
            find(&run_checks(&cfg(VsockMode::Vhost, 1024), &mac), "host os").level,
            Level::Fail
        );
    }

    #[test]
    fn urls_are_refused() {
        for u in [
            "https://updates.cdn-apple.com/x/iPhone17,3_26.6.2_23G90_Restore.ipsw",
            "HTTP://example.com/a.ipsw",
            "ftp://x/y",
            "www.apple.com/a.ipsw",
        ] {
            let e = validate_ipsw(IpswKind::Ios, u).unwrap_err().to_string();
            assert!(e.contains("never downloads"), "{e}");
        }
    }

    #[test]
    fn local_files_are_checked() {
        let d = tempfile::tempdir().unwrap();
        assert!(validate_ipsw(IpswKind::Ios, &d.path().display().to_string()).is_err());
        let empty = d.path().join("e.ipsw");
        std::fs::write(&empty, b"").unwrap();
        assert!(validate_ipsw(IpswKind::Ios, &empty.display().to_string())
            .unwrap_err()
            .to_string()
            .contains("empty"));
        let small = d.path().join("s.ipsw");
        std::fs::write(&small, b"PK\x03\x04").unwrap();
        let i = validate_ipsw(IpswKind::Ios, &small.display().to_string()).unwrap();
        assert_eq!(i.bytes, 4);
        assert_eq!(i.matches_tested, None);
        assert_eq!(i.warnings.len(), 2);
        assert!(validate_ipsw(IpswKind::Ios, "/nonexistent/x.ipsw").is_err());
    }

    #[test]
    fn tested_sizes_match() {
        let i = ipsw_info(IpswKind::Ios, "a.ipsw".into(), 11_254_382_122);
        assert_eq!(
            i.matches_tested,
            Some("iPhone17,3_26.6.2_23G90_Restore.ipsw")
        );
        assert!(i.warnings.is_empty());
        let c = ipsw_info(IpswKind::CloudOs, "c".into(), 1_199_454_323);
        assert!(c.matches_tested.is_some() && c.warnings.is_empty());
        // The cloudOS file passed as the iOS IPSW.
        let swapped = ipsw_info(IpswKind::Ios, "c".into(), 1_199_454_323);
        assert!(swapped.warnings.iter().any(|w| w.contains("cloudOS file")));
    }

    #[test]
    fn plan_uses_local_paths_and_quotes() {
        let ios = ipsw_info(
            IpswKind::Ios,
            "/data/my ipsws/iPhone.ipsw".into(),
            11_254_382_122,
        );
        let cos = ipsw_info(
            IpswKind::CloudOs,
            "/data/it's/cloud.ipsw".into(),
            1_199_454_323,
        );
        let steps = create_plan("vms", "myphone", &ios, &cos);
        let s = plan_script(&steps);
        assert!(
            s.contains("-i '/data/my ipsws/iPhone.ipsw' -c '/data/it'\\''s/cloud.ipsw'"),
            "{s}"
        );
        assert!(!s.contains("http"), "{s}");
        assert!(s.contains("fw patch -l 'vms' 'myphone'"));
        assert!(s.contains("fw snapshot-flip"));
        assert!(s.starts_with("#!/usr/bin/env bash"));
        // fw patch always follows fw prepare.
        let prep = s.find("fw prepare").unwrap();
        assert!(s[prep..].contains("fw patch"));
        assert!(steps.iter().filter(|x| x.root).count() >= 3);
    }

    #[test]
    fn render_marks_levels() {
        let t = render(
            "x",
            &[
                PrepCheck::new("a", Level::Ok, "fine", ""),
                PrepCheck::new("b", Level::Fail, "bad", "fix it"),
            ],
        );
        assert!(t.contains("[ ok ] a: fine"));
        assert!(t.contains("[FAIL] b: bad\n       hint: fix it"));
    }
}
