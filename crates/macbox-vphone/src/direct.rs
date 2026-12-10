//! Direct launch: exec QEMU ourselves, reproducing `run-vphone.sh`'s argument and
//! environment construction (vphone-linux commit 5c4e0ec), with one addition: guest RAM can
//! be a `memory-backend-memfd` on every host (`MACBOX_VPHONE_MEMFD=1`).
//!
//! Why: run-vphone.sh only uses a sealed memfd on hosts with pages of 16 KiB or more, and
//! otherwise puts guest RAM in a `/dev/shm` file (run-vphone.sh:113-130). Containers usually
//! get a 64 MB `/dev/shm`, so a GFX VM dies with SIGBUS unless the container was started with
//! `--shm-size` (vphone-ios-runner docs: `--shm-size=12g`). A memfd lives on the kernel's
//! internal shmem mount, which `/dev/shm`'s size limit does not apply to.
//!
//! **Caveat, from run-vphone.sh:119-120:** off 16 KiB-page hosts the script avoids memfd on
//! purpose: "reims-vgpu's per-task processes map guest RAM in whole guest pages (memfd has no
//! align)". With `GFX_ISOLATION` on (the default) a memfd on a 4 KiB host may therefore break
//! the GPU. vphone-ios-runner's CRIU experiments ran with `GFX_ISOLATION=off`
//! (perf/gcp/criu-try.sh:37). memfd on 4 KiB hosts is never exercised by any upstream script;
//! macbox logs a warning when it is combined with process isolation.
//!
//! Every construction step below cites the run-vphone.sh line it reproduces. Environment
//! variables the script reads that are not `VphoneConfig` fields (`QEMU`, `GFX_RES`,
//! `GFX_MODES`, `GFX_PPI`, `GFX_ISOLATION`, `VK_DRIVER_FILES`, `LOG`, `DFLAGS`, `TRACE`, `GDB`,
//! `VPHONE_CPUS`, the `VPHONE_*` tuning knobs, ...) are read from the process environment
//! with the script's defaults, so both modes honour them alike.

use std::path::{Path, PathBuf};

use macbox_core::{Accel, Error, Result, VphoneConfig, VsockMode};

use crate::launcher::{self, LaunchMode, LaunchPlan};

/// Environment lookup (`None` = unset, `Some("")` = set but empty).
pub type EnvLookup<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Facts read from the VM bundle directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmFacts {
    /// `ecid` file content minus spaces and newlines (`tr -d ' \n'`, run-vphone.sh:30).
    pub ecid: String,
    /// Boot ROM file name (config.plist `romImages.avpBooter`, else
    /// `AVPBooter.vresearch1.bin`; run-vphone.sh:34,36).
    pub rom_name: String,
    /// SEP ROM file name (`romImages.avpSEPBooter`, else `AVPSEPBooter.vresearch1.bin`;
    /// run-vphone.sh:35,37).
    pub seprom_name: String,
    /// `serial` file content minus spaces and newlines, if present (run-vphone.sh:40).
    pub serial: Option<String>,
    /// `Disk.qcow2` overlay present (run-vphone.sh:54).
    pub has_disk_qcow2: bool,
    /// `SEPStorage` present (run-vphone.sh:81).
    pub has_sep_storage: bool,
    /// `gfx-res` file content with trailing newlines removed, if readable (run-vphone.sh:94).
    pub gfx_res: Option<String>,
}

const DEFAULT_ROM: &str = "AVPBooter.vresearch1.bin";
const DEFAULT_SEPROM: &str = "AVPSEPBooter.vresearch1.bin";

impl VmFacts {
    /// Read the facts from `vm_dir`. A missing `ecid` is an error (the script exits under
    /// `set -e`); an unreadable `config.plist` falls back to the default ROM names, exactly as
    /// the script's `python3 ... 2>/dev/null` does.
    pub fn read(vm_dir: &Path) -> Result<Self> {
        let ecid_path = vm_dir.join("ecid");
        let ecid = std::fs::read_to_string(&ecid_path)
            .map_err(|e| {
                Error::Config(format!(
                    "{}: {e} (the VM bundle needs an ecid file, run-vphone.sh:30)",
                    ecid_path.display()
                ))
            })
            .map(|s| strip_space_newline(&s))?;
        let (rom, seprom) = rom_images(&vm_dir.join("config.plist"));
        let serial_path = vm_dir.join("serial");
        let serial = if serial_path.is_file() {
            Some(strip_space_newline(
                &std::fs::read_to_string(&serial_path)
                    .map_err(|e| Error::Config(format!("{}: {e}", serial_path.display())))?,
            ))
        } else {
            None
        };
        Ok(VmFacts {
            ecid,
            rom_name: rom
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| DEFAULT_ROM.into()),
            seprom_name: seprom
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| DEFAULT_SEPROM.into()),
            serial,
            has_disk_qcow2: vm_dir.join("Disk.qcow2").is_file(),
            has_sep_storage: vm_dir.join("SEPStorage").is_file(),
            gfx_res: std::fs::read_to_string(vm_dir.join("gfx-res"))
                .ok()
                .map(|s| s.trim_end_matches('\n').to_string()),
        })
    }
}

fn strip_space_newline(s: &str) -> String {
    s.chars().filter(|c| *c != ' ' && *c != '\n').collect()
}

/// `romImages.avpBooter` / `.avpSEPBooter` from config.plist (XML or binary), like
/// run-vphone.sh:34-35's plistlib one-liners. Errors yield `None` (the script discards them).
fn rom_images(path: &Path) -> (Option<String>, Option<String>) {
    let value = match plist::Value::from_file(path) {
        Ok(v) => v,
        Err(e) => {
            if path.exists() {
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "config.plist unreadable; using the default ROM names like run-vphone.sh"
                );
            }
            return (None, None);
        }
    };
    let roms = value
        .as_dictionary()
        .and_then(|d| d.get("romImages"))
        .and_then(plist::Value::as_dictionary);
    let get = |k: &str| {
        roms.and_then(|r| r.get(k))
            .and_then(plist::Value::as_string)
            .map(str::to_string)
    };
    (get("avpBooter"), get("avpSEPBooter"))
}

/// NVIDIA ICD manifests the script probes, in order (run-vphone.sh:140).
pub const NVIDIA_ICDS: [&str; 2] = [
    "/usr/share/vulkan/icd.d/nvidia_icd.x86_64.json",
    "/usr/share/vulkan/icd.d/nvidia_icd.json",
];
/// lavapipe ICD manifests the script probes on WSL, in order (run-vphone.sh:150).
pub const LAVAPIPE_ICDS: [&str; 2] = [
    "/usr/share/vulkan/icd.d/lvp_icd.json",
    "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json",
];

/// Host facts the script consults.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DirectHost {
    /// `getconf PAGESIZE` (run-vphone.sh:116).
    pub page_size: u64,
    /// `/dev/shm` free bytes (`stat -f -c '%a * %S'`, run-vphone.sh:123).
    pub shm_free_bytes: Option<u64>,
    /// `/sys/devices/cpu_core/cpus` content when readable (run-vphone.sh:235-236).
    pub cpu_core_list: Option<String>,
    /// Which of [`NVIDIA_ICDS`] / [`LAVAPIPE_ICDS`] exist.
    pub existing_icds: Vec<String>,
    /// `/proc/sys/kernel/osrelease` mentions Microsoft (WSL2, run-vphone.sh:144).
    pub wsl: bool,
}

impl DirectHost {
    /// Gather the facts from this host.
    pub fn detect(page_size: u64) -> Self {
        DirectHost {
            page_size,
            shm_free_bytes: crate::caps::free_bytes(Path::new("/dev/shm")),
            cpu_core_list: std::fs::read_to_string("/sys/devices/cpu_core/cpus")
                .ok()
                .map(|s| s.trim_end_matches('\n').to_string()),
            existing_icds: NVIDIA_ICDS
                .iter()
                .chain(LAVAPIPE_ICDS.iter())
                .filter(|p| Path::new(p).is_file())
                .map(|p| p.to_string())
                .collect(),
            wsl: std::fs::read_to_string("/proc/sys/kernel/osrelease")
                .map(|s| s.to_ascii_lowercase().contains("microsoft"))
                .unwrap_or(false),
        }
    }
}

/// `${NAME:-default}`: unset or empty takes the default.
fn or_default(env: EnvLookup<'_>, name: &str, default: &str) -> String {
    env(name)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// `[ -n "${NAME:-}" ]`.
fn non_empty(env: EnvLookup<'_>, name: &str) -> Option<String> {
    env(name).filter(|v| !v.is_empty())
}

/// Validate `GFX_PPI` like run-vphone.sh:99-109: ASCII decimal, 1..=65535, leading zeros ok.
pub fn parse_gfx_ppi(value: &str) -> Result<u32> {
    let bad = || Error::Config("run-vphone.sh: GFX_PPI must be an integer from 1 to 65535".into());
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let digits = value.trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    if digits.len() > 5 {
        return Err(bad());
    }
    match digits.parse::<u32>() {
        Ok(n) if (1..=65535).contains(&n) => Ok(n),
        _ => Err(bad()),
    }
}

/// Build the direct-launch plan. Pure: all I/O facts come in through `vm`, `host` and `env`.
pub fn direct_plan(
    cfg: &VphoneConfig,
    accel: Accel,
    accel_reason: String,
    vm: &VmFacts,
    host: &DirectHost,
    env: EnvLookup<'_>,
    memfd: bool,
) -> Result<LaunchPlan> {
    let vmd = cfg.vm_dir.to_string_lossy().into_owned();
    let mem = format!("{}M", cfg.memory_mb); // MEM as Script mode exports it (launcher.rs)
    let mut env_out: Vec<(String, String)> = launcher::launch_env(cfg, accel);
    let mut env_remove = Vec::new();
    let mut create_dirs = Vec::new();
    let mut remove_files = Vec::new();

    // run-vphone.sh:26: QEMU defaults to this checkout's build.
    let qemu = env("QEMU")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.vphone_dir.join("qemu/build/qemu-system-aarch64"));

    // run-vphone.sh:38,40: the machine string.
    let mut machine = format!(
        "vresearch101,ecid={},sep-rom={vmd}/{}",
        vm.ecid, vm.seprom_name
    );
    if let Some(serial) = &vm.serial {
        machine.push_str(&format!(",serial={serial}"));
    }

    // run-vphone.sh:46-50: accelerator.
    let mut args: Vec<String> = match accel {
        Accel::Kvm => vec!["-accel".into(), "kvm,kernel-irqchip=off".into()],
        _ => vec!["-accel".into(), format!("tcg,tb-size={}", cfg.tb_size_mb)],
    };
    // run-vphone.sh:54-60: root disk, with or without a Disk.qcow2 overlay.
    let (disk_pflash, disk_root) = if vm.has_disk_qcow2 {
        (
            format!("file={vmd}/Disk.img,if=pflash,format=raw,readonly=on,file.locking=off"),
            format!("file={vmd}/Disk.qcow2,if=none,id=root-pci,format=qcow2"),
        )
    } else {
        (
            format!("file={vmd}/Disk.img,if=pflash,format=raw,file.locking=off"),
            format!("file={vmd}/Disk.img,if=none,id=root-pci,format=raw,file.locking=off"),
        )
    };
    // run-vphone.sh:61-78.
    args.extend([
        "-smp".into(),
        format!("{},maxcpus={}", cfg.cpus, cfg.cpus.saturating_add(1)), // :63
        "-m".into(),
        mem.clone(),
        "-bios".into(), // :64
        format!("{vmd}/{}", vm.rom_name),
        "-drive".into(), // :67
        format!("file={vmd}/nvram.bin,if=pflash,format=raw,offset=16384,file.locking=off"),
        "-drive".into(), // :68
        disk_pflash,
        "-drive".into(), // :71
        disk_root,
        "-drive".into(), // :76
        format!("file={vmd}/nvram.bin,if=none,id=aux-pci,format=raw,offset=16384,file.locking=off"),
        "-serial".into(), // :77
        "mon:stdio".into(),
    ]);
    // run-vphone.sh:81-83.
    if vm.has_sep_storage {
        args.push("-drive".into());
        args.push(format!(
            "file={vmd}/SEPStorage,if=none,id=sep-storage,format=raw,file.locking=off"
        ));
    }

    if cfg.gfx {
        // run-vphone.sh:94: GFX_RES from env, else the VM's gfx-res file, else 1290x2796.
        let gfx_res = non_empty(env, "GFX_RES").unwrap_or_else(|| {
            vm.gfx_res
                .clone()
                .unwrap_or_else(|| "1290x2796".to_string())
        });
        // :95
        machine.push_str(&format!(
            ",gfx-device=apple-gfx-mmio,memory-backend=ram0,gfx-modes={}",
            or_default(env, "GFX_MODES", &format!("{gfx_res}@60"))
        ));
        // :98-112
        if let Some(ppi) = non_empty(env, "GFX_PPI") {
            let ppi = parse_gfx_ppi(&ppi)?;
            args.push("-global".into());
            args.push(format!("apple-gfx-mmio.pixels-per-inch={ppi}"));
        }
        let isolation = or_default(env, "GFX_ISOLATION", "on");
        // :116-130, plus macbox's memfd override.
        let ram_backend = if host.page_size >= 16384 || memfd {
            if memfd && host.page_size < 16384 {
                if isolation != "off" {
                    tracing::warn!(
                        page_size = host.page_size,
                        "MACBOX_VPHONE_MEMFD=1 on a host with pages under 16 KiB and GPU \
                         process isolation on: run-vphone.sh avoids this because reims-vgpu's \
                         per-task processes map guest RAM in whole guest pages and memfd has no \
                         align (run-vphone.sh:119-120); untested, consider GFX_ISOLATION=off"
                    );
                } else {
                    tracing::info!("guest RAM in a sealed memfd (MACBOX_VPHONE_MEMFD=1)");
                }
            }
            format!("memory-backend-memfd,id=ram0,size={mem},share=on,seal=on")
        } else {
            let need = u64::from(cfg.memory_mb) * 1024 * 1024;
            let shm = host.shm_free_bytes.ok_or_else(|| {
                Error::Config("run-vphone.sh: cannot stat /dev/shm (run-vphone.sh:123)".into())
            })?;
            if need > shm {
                return Err(Error::Config(format!(
                    "run-vphone.sh: /dev/shm has {} MiB free, the guest's RAM needs {mem}. Free \
                     it up, enlarge it (sudo mount -o remount,size=12G /dev/shm; containers: \
                     --shm-size), or set MACBOX_VPHONE_MEMFD=1 with MACBOX_VPHONE_LAUNCH=direct",
                    shm / (1024 * 1024)
                )));
            }
            format!("memory-backend-file,id=ram0,size={mem},mem-path=/dev/shm,share=on,align=2M")
        };
        // :131-133
        args.extend([
            "-object".into(),
            ram_backend,
            "-global".into(),
            format!("apple-gfx-mmio.resolution={gfx_res}"),
            "-global".into(),
            format!("apple-gfx-mmio.process-isolation={isolation}"),
        ]);
        // :134-135 (WINDOW is always 0 for macbox, see launcher::launch_env).
        env_out.push(("REIMS_VGPU_WINDOW".into(), "0".into()));
        env_out.push((
            "REIMS_VGPU_WINDOW_TITLE".into(),
            or_default(env, "REIMS_VGPU_WINDOW_TITLE", "vphone-linux"),
        ));
        // :139-157: pick the Vulkan ICD.
        let mut vk = non_empty(env, "VK_DRIVER_FILES");
        if vk.is_none() {
            vk = NVIDIA_ICDS
                .iter()
                .find(|p| host.existing_icds.iter().any(|e| e == *p))
                .map(|p| p.to_string());
            if let Some(icd) = &vk {
                env_out.push(("VK_DRIVER_FILES".into(), icd.clone()));
            }
        }
        if vk.is_none() && host.wsl {
            if let Some(icd) = LAVAPIPE_ICDS
                .iter()
                .find(|p| host.existing_icds.iter().any(|e| e == *p))
            {
                env_out.push(("VK_DRIVER_FILES".into(), icd.to_string()));
            }
            env_out.push((
                "LP_NUM_THREADS".into(),
                or_default(env, "LP_NUM_THREADS", "4"),
            ));
        }
        // :161-162: `${REIMS_VGPU_CENSUS_DIR-$PWD/runs/census}` (note `-`, not `:-`): set
        // but empty disables the census. $PWD is vphone_dir (the launch cwd).
        let census = match env("REIMS_VGPU_CENSUS_DIR") {
            Some(v) => v,
            None => cfg
                .vphone_dir
                .join("runs/census")
                .to_string_lossy()
                .into_owned(),
        };
        if census.is_empty() {
            env_remove.push("REIMS_VGPU_CENSUS_DIR".into());
        } else {
            create_dirs.push(PathBuf::from(&census));
            env_out.push(("REIMS_VGPU_CENSUS_DIR".into(), census));
        }
    } else if memfd {
        tracing::debug!(
            "MACBOX_VPHONE_MEMFD=1 has no effect with gfx = false: run-vphone.sh adds a RAM \
             backend only for the GPU (run-vphone.sh:85-131)"
        );
    }

    // :167-185: TCG tuning knobs, `${X:-default}`.
    for (name, default) in [
        ("VPHONE_TARGET_PAGE_BITS", "14"),
        ("VPHONE_TLB_RANGE_PAGES", "1"),
        ("VPHONE_XPAGE_LINKS", "1"),
        ("VPHONE_RET_PREFETCH", "2"),
        ("QEMU_TLB_UNSYNCED", "2"),
        ("VPHONE_XHCI_NONREMOVABLE", "0x1fe"),
    ] {
        env_out.push((name.into(), or_default(env, name, default)));
    }
    // :186
    args.push("-display".into());
    args.push("none".into());

    // :199-216: vsock (macbox always passes uds or vhost, never auto).
    if cfg.cid != 0 {
        let sock = cfg.vsock_dir.join(format!("{}.sock", cfg.cid));
        match cfg.vsock {
            VsockMode::Uds => {
                create_dirs.push(cfg.vsock_dir.clone());
                args.push("-device".into());
                args.push(format!(
                    "virtio-vsock-uds-pci,guest-cid={},uds-path={}",
                    cfg.cid,
                    sock.to_string_lossy()
                ));
            }
            VsockMode::Vhost => {
                remove_files.push(sock);
                args.push("-device".into());
                args.push(format!("vhost-vsock-pci,guest-cid={}", cfg.cid));
            }
        }
    }
    // :221-225: the window toolbar only runs with WINDOW=1, which macbox never sets.

    // :227-230: debugging switches.
    if let Some(log) = non_empty(env, "LOG") {
        args.extend(["-D".into(), log]);
    }
    if let Some(d) = non_empty(env, "DFLAGS") {
        args.extend(["-d".into(), d]);
    }
    if let Some(t) = non_empty(env, "TRACE") {
        args.extend(["-trace".into(), t]);
    }
    if let Some(port) = non_empty(env, "GDB") {
        args.extend(["-gdb".into(), format!("tcp:127.0.0.1:{port}"), "-S".into()]);
    }

    // :239,241: `-M machine`, the args, then the caller's extra args ("$@").
    let mut qemu_argv = vec!["-M".to_string(), machine];
    qemu_argv.extend(args);
    qemu_argv.extend(launcher::launch_args(cfg).into_iter().skip(1)); // skip the vm dir

    // :235-240: taskset onto performance cores. `${VPHONE_CPUS+x}`: set-but-empty disables.
    let cpus = match env("VPHONE_CPUS") {
        Some(v) => v,
        None => host.cpu_core_list.clone().unwrap_or_default(),
    };
    let (program, argv) = if cpus.is_empty() {
        (qemu.clone(), qemu_argv)
    } else {
        let mut a = vec!["-c".to_string(), cpus, qemu.to_string_lossy().into_owned()];
        a.extend(qemu_argv);
        (PathBuf::from("taskset"), a)
    };

    Ok(LaunchPlan {
        mode: LaunchMode::Direct,
        program,
        args: argv,
        env: env_out,
        env_remove,
        current_dir: cfg.vphone_dir.clone(),
        create_dirs,
        remove_files,
        qemu: Some(qemu),
        accel,
        accel_reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg() -> VphoneConfig {
        VphoneConfig {
            vphone_dir: "/opt/vl".into(),
            vm_dir: "/vm".into(),
            memory_mb: 4096,
            cpus: 4,
            accel: Accel::Tcg,
            tb_size_mb: 1024,
            gfx: true,
            cid: 5,
            vsock: VsockMode::Uds,
            vsock_dir: "/run/vs".into(),
            qmp_socket: "/run/qmp.sock".into(),
            snapshot: None,
            wda_port: Some(8300),
            extra_qemu_args: vec!["-D".into(), "/tmp/q.log".into()],
            boot_timeout_secs: 10,
        }
    }

    fn vm() -> VmFacts {
        VmFacts {
            ecid: "0x1122AABB".into(),
            rom_name: DEFAULT_ROM.into(),
            seprom_name: DEFAULT_SEPROM.into(),
            serial: None,
            has_disk_qcow2: true,
            has_sep_storage: true,
            gfx_res: None,
        }
    }

    fn x86_host() -> DirectHost {
        DirectHost {
            page_size: 4096,
            shm_free_bytes: Some(8 << 30),
            cpu_core_list: None,
            existing_icds: vec![],
            wsl: false,
        }
    }

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| m.get(k).cloned()
    }

    fn env_map(p: &LaunchPlan) -> HashMap<String, String> {
        p.env.iter().cloned().collect()
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn tcg_gfx_shm_full_argv() {
        let p = direct_plan(
            &cfg(),
            Accel::Tcg,
            "r".into(),
            &vm(),
            &x86_host(),
            &env_of(&[]),
            false,
        )
        .unwrap();
        assert_eq!(
            p.program,
            PathBuf::from("/opt/vl/qemu/build/qemu-system-aarch64")
        );
        assert_eq!(
            p.args,
            s(&[
                "-M",
                "vresearch101,ecid=0x1122AABB,sep-rom=/vm/AVPSEPBooter.vresearch1.bin,gfx-device=apple-gfx-mmio,memory-backend=ram0,gfx-modes=1290x2796@60",
                "-accel",
                "tcg,tb-size=1024",
                "-smp",
                "4,maxcpus=5",
                "-m",
                "4096M",
                "-bios",
                "/vm/AVPBooter.vresearch1.bin",
                "-drive",
                "file=/vm/nvram.bin,if=pflash,format=raw,offset=16384,file.locking=off",
                "-drive",
                "file=/vm/Disk.img,if=pflash,format=raw,readonly=on,file.locking=off",
                "-drive",
                "file=/vm/Disk.qcow2,if=none,id=root-pci,format=qcow2",
                "-drive",
                "file=/vm/nvram.bin,if=none,id=aux-pci,format=raw,offset=16384,file.locking=off",
                "-serial",
                "mon:stdio",
                "-drive",
                "file=/vm/SEPStorage,if=none,id=sep-storage,format=raw,file.locking=off",
                "-object",
                "memory-backend-file,id=ram0,size=4096M,mem-path=/dev/shm,share=on,align=2M",
                "-global",
                "apple-gfx-mmio.resolution=1290x2796",
                "-global",
                "apple-gfx-mmio.process-isolation=on",
                "-display",
                "none",
                "-device",
                "virtio-vsock-uds-pci,guest-cid=5,uds-path=/run/vs/5.sock",
                "-qmp",
                "unix:/run/qmp.sock,server,nowait",
                "-nic",
                "user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:8300-:8100",
                "-D",
                "/tmp/q.log",
            ])
        );
        let e = env_map(&p);
        for (k, v) in [
            ("MEM", "4096M"),
            ("SMP", "4"),
            ("ACCEL", "tcg"),
            ("TB_SIZE", "1024"),
            ("GFX", "1"),
            ("WINDOW", "0"),
            ("CID", "5"),
            ("VSOCK", "uds"),
            ("VSOCK_DIR", "/run/vs"),
            ("REIMS_VGPU_WINDOW", "0"),
            ("REIMS_VGPU_WINDOW_TITLE", "vphone-linux"),
            ("REIMS_VGPU_CENSUS_DIR", "/opt/vl/runs/census"),
            ("VPHONE_TARGET_PAGE_BITS", "14"),
            ("VPHONE_TLB_RANGE_PAGES", "1"),
            ("VPHONE_XPAGE_LINKS", "1"),
            ("VPHONE_RET_PREFETCH", "2"),
            ("QEMU_TLB_UNSYNCED", "2"),
            ("VPHONE_XHCI_NONREMOVABLE", "0x1fe"),
        ] {
            assert_eq!(e.get(k).map(String::as_str), Some(v), "{k}");
        }
        assert!(!e.contains_key("VK_DRIVER_FILES"));
        assert_eq!(
            p.create_dirs,
            vec![
                PathBuf::from("/opt/vl/runs/census"),
                PathBuf::from("/run/vs")
            ]
        );
        assert!(p.remove_files.is_empty());
        assert_eq!(p.current_dir, PathBuf::from("/opt/vl"));
    }

    #[test]
    fn memfd_override_on_4k_host_skips_shm_check() {
        let mut host = x86_host();
        host.shm_free_bytes = Some(64 << 20); // a container's 64 MB /dev/shm
        let err = direct_plan(
            &cfg(),
            Accel::Tcg,
            "r".into(),
            &vm(),
            &host,
            &env_of(&[]),
            false,
        )
        .unwrap_err();
        assert!(err.to_string().contains("MACBOX_VPHONE_MEMFD=1"), "{err}");

        let p = direct_plan(
            &cfg(),
            Accel::Tcg,
            "r".into(),
            &vm(),
            &host,
            &env_of(&[]),
            true,
        )
        .unwrap();
        let i = p.args.iter().position(|a| a == "-object").unwrap();
        assert_eq!(
            p.args[i + 1],
            "memory-backend-memfd,id=ram0,size=4096M,share=on,seal=on"
        );
        assert!(!p.args.iter().any(|a| a.contains("/dev/shm")));
    }

    #[test]
    fn kvm_16k_host_uses_memfd_like_the_script() {
        let mut host = x86_host();
        host.page_size = 16384;
        host.shm_free_bytes = None; // never consulted
        let mut c = cfg();
        c.vsock = VsockMode::Vhost;
        c.cid = 3;
        c.wda_port = None;
        c.extra_qemu_args.clear();
        let p = direct_plan(
            &c,
            Accel::Kvm,
            "r".into(),
            &vm(),
            &host,
            &env_of(&[]),
            false,
        )
        .unwrap();
        assert_eq!(&p.args[2..4], &s(&["-accel", "kvm,kernel-irqchip=off"])[..]);
        assert!(p
            .args
            .contains(&"memory-backend-memfd,id=ram0,size=4096M,share=on,seal=on".to_string()));
        assert_eq!(
            &p.args[p.args.len() - 4..],
            &s(&[
                "-device",
                "vhost-vsock-pci,guest-cid=3",
                "-qmp",
                "unix:/run/qmp.sock,server,nowait"
            ])[..]
        );
        assert_eq!(p.remove_files, vec![PathBuf::from("/run/vs/3.sock")]);
        assert_eq!(env_map(&p).get("ACCEL").map(String::as_str), Some("kvm"));
    }

    #[test]
    fn no_gfx_raw_disk_cid0_serial_and_custom_roms() {
        let mut c = cfg();
        c.gfx = false;
        c.cid = 0;
        c.wda_port = None;
        c.extra_qemu_args.clear();
        let v = VmFacts {
            ecid: "abc".into(),
            rom_name: "OpenAVB.bin".into(),
            seprom_name: "OpenSEP.bin".into(),
            serial: Some("SN123".into()),
            has_disk_qcow2: false,
            has_sep_storage: false,
            gfx_res: Some("448x932".into()),
        };
        let p = direct_plan(
            &c,
            Accel::Tcg,
            "r".into(),
            &v,
            &x86_host(),
            &env_of(&[]),
            true,
        )
        .unwrap();
        assert_eq!(
            p.args,
            s(&[
                "-M",
                "vresearch101,ecid=abc,sep-rom=/vm/OpenSEP.bin,serial=SN123",
                "-accel",
                "tcg,tb-size=1024",
                "-smp",
                "4,maxcpus=5",
                "-m",
                "4096M",
                "-bios",
                "/vm/OpenAVB.bin",
                "-drive",
                "file=/vm/nvram.bin,if=pflash,format=raw,offset=16384,file.locking=off",
                "-drive",
                "file=/vm/Disk.img,if=pflash,format=raw,file.locking=off",
                "-drive",
                "file=/vm/Disk.img,if=none,id=root-pci,format=raw,file.locking=off",
                "-drive",
                "file=/vm/nvram.bin,if=none,id=aux-pci,format=raw,offset=16384,file.locking=off",
                "-serial",
                "mon:stdio",
                "-display",
                "none",
                "-qmp",
                "unix:/run/qmp.sock,server,nowait",
            ])
        );
        assert!(p.create_dirs.is_empty() && p.remove_files.is_empty());
        assert!(!env_map(&p).contains_key("REIMS_VGPU_WINDOW"));
    }

    #[test]
    fn env_overrides_and_debug_switches() {
        let env = env_of(&[
            ("QEMU", "/usr/local/bin/qemu-vphone"),
            ("GFX_RES", "860x1864"),
            ("GFX_PPI", "0460"),
            ("GFX_ISOLATION", "off"),
            ("REIMS_VGPU_CENSUS_DIR", ""),
            ("VPHONE_TARGET_PAGE_BITS", "12"),
            ("LOG", "/tmp/qemu.log"),
            ("DFLAGS", "guest_errors"),
            ("TRACE", "apple_gfx*"),
            ("GDB", "1234"),
            ("VPHONE_CPUS", "0-7"),
        ]);
        let mut c = cfg();
        c.wda_port = None;
        c.extra_qemu_args.clear();
        let mut host = x86_host();
        host.cpu_core_list = Some("0-15".into()); // VPHONE_CPUS wins
        host.existing_icds = vec![NVIDIA_ICDS[1].into()];
        let p = direct_plan(&c, Accel::Tcg, "r".into(), &vm(), &host, &env, false).unwrap();
        assert_eq!(p.program, PathBuf::from("taskset"));
        assert_eq!(
            &p.args[..4],
            &s(&["-c", "0-7", "/usr/local/bin/qemu-vphone", "-M"])[..]
        );
        assert!(p.args[4].ends_with(",gfx-modes=860x1864@60"));
        let a = &p.args;
        let ppi = a
            .iter()
            .position(|x| x == "apple-gfx-mmio.pixels-per-inch=460")
            .unwrap();
        let obj = a.iter().position(|x| x == "-object").unwrap();
        assert!(
            ppi < obj,
            "GFX_PPI -global precedes -object (run-vphone.sh:111,131)"
        );
        assert!(a.contains(&"apple-gfx-mmio.resolution=860x1864".to_string()));
        assert!(a.contains(&"apple-gfx-mmio.process-isolation=off".to_string()));
        assert_eq!(
            &a[a.len() - 11..],
            &s(&[
                "-D",
                "/tmp/qemu.log",
                "-d",
                "guest_errors",
                "-trace",
                "apple_gfx*",
                "-gdb",
                "tcp:127.0.0.1:1234",
                "-S",
                "-qmp",
                "unix:/run/qmp.sock,server,nowait",
            ])[..]
        );
        let e = env_map(&p);
        assert_eq!(
            e.get("VK_DRIVER_FILES").map(String::as_str),
            Some(NVIDIA_ICDS[1])
        );
        assert_eq!(
            e.get("VPHONE_TARGET_PAGE_BITS").map(String::as_str),
            Some("12")
        );
        assert!(!e.contains_key("REIMS_VGPU_CENSUS_DIR"));
        assert_eq!(p.env_remove, vec!["REIMS_VGPU_CENSUS_DIR".to_string()]);

        // Hybrid host without VPHONE_CPUS: taskset onto P-cores; set-but-empty disables.
        let p = direct_plan(
            &c,
            Accel::Tcg,
            "r".into(),
            &vm(),
            &host,
            &env_of(&[]),
            false,
        )
        .unwrap();
        assert_eq!(&p.args[..2], &s(&["-c", "0-15"])[..]);
        let p = direct_plan(
            &c,
            Accel::Tcg,
            "r".into(),
            &vm(),
            &host,
            &env_of(&[("VPHONE_CPUS", "")]),
            false,
        )
        .unwrap();
        assert_eq!(
            p.program,
            PathBuf::from("/opt/vl/qemu/build/qemu-system-aarch64")
        );
    }

    #[test]
    fn wsl_picks_lavapipe_and_thread_cap() {
        let mut host = x86_host();
        host.wsl = true;
        host.existing_icds = vec![LAVAPIPE_ICDS[1].into()];
        let p = direct_plan(
            &cfg(),
            Accel::Tcg,
            "r".into(),
            &vm(),
            &host,
            &env_of(&[]),
            false,
        )
        .unwrap();
        let e = env_map(&p);
        assert_eq!(
            e.get("VK_DRIVER_FILES").map(String::as_str),
            Some(LAVAPIPE_ICDS[1])
        );
        assert_eq!(e.get("LP_NUM_THREADS").map(String::as_str), Some("4"));
    }

    #[test]
    fn gfx_ppi_validation() {
        assert_eq!(parse_gfx_ppi("460").unwrap(), 460);
        assert_eq!(parse_gfx_ppi("000065535").unwrap(), 65535);
        for bad in ["0", "65536", "-1", "4a", "", "123456", "٣"] {
            assert!(parse_gfx_ppi(bad).is_err(), "{bad}");
        }
        let err = direct_plan(
            &cfg(),
            Accel::Tcg,
            "r".into(),
            &vm(),
            &x86_host(),
            &env_of(&[("GFX_PPI", "abc")]),
            false,
        )
        .unwrap_err();
        assert!(matches!(err, Error::Config(_)));
    }

    #[test]
    fn shm_unknown_is_an_error() {
        let mut host = x86_host();
        host.shm_free_bytes = None;
        assert!(direct_plan(
            &cfg(),
            Accel::Tcg,
            "r".into(),
            &vm(),
            &host,
            &env_of(&[]),
            false
        )
        .is_err());
    }

    #[test]
    fn vm_facts_read_from_bundle() {
        let d = tempfile::tempdir().unwrap();
        let vm = d.path();
        assert!(matches!(VmFacts::read(vm), Err(Error::Config(_))));
        std::fs::write(vm.join("ecid"), "0x 11 22\n").unwrap();
        let f = VmFacts::read(vm).unwrap();
        assert_eq!(f.ecid, "0x1122");
        assert_eq!(f.rom_name, DEFAULT_ROM);
        assert_eq!(f.seprom_name, DEFAULT_SEPROM);
        assert_eq!(
            (f.serial.as_deref(), f.has_disk_qcow2, f.has_sep_storage),
            (None, false, false)
        );

        // XML plist, as make-bundle.py writes (plistlib default).
        std::fs::write(
            vm.join("config.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>romImages</key><dict>
<key>avpBooter</key><string>OpenAVB.bin</string>
<key>avpSEPBooter</key><string>OpenSEP.bin</string></dict></dict></plist>"#,
        )
        .unwrap();
        std::fs::write(vm.join("serial"), "SN 1\n").unwrap();
        std::fs::write(vm.join("gfx-res"), "448x932\n").unwrap();
        std::fs::write(vm.join("Disk.qcow2"), b"").unwrap();
        std::fs::write(vm.join("SEPStorage"), b"").unwrap();
        let f = VmFacts::read(vm).unwrap();
        assert_eq!(
            (f.rom_name.as_str(), f.seprom_name.as_str()),
            ("OpenAVB.bin", "OpenSEP.bin")
        );
        assert_eq!(f.serial.as_deref(), Some("SN1"));
        assert_eq!(f.gfx_res.as_deref(), Some("448x932"));
        assert!(f.has_disk_qcow2 && f.has_sep_storage);

        // Binary plist with only avpBooter; the SEP ROM keeps its default.
        let mut roms = plist::Dictionary::new();
        roms.insert("avpBooter".into(), "X.bin".into());
        let mut root = plist::Dictionary::new();
        root.insert("romImages".into(), plist::Value::Dictionary(roms));
        plist::Value::Dictionary(root)
            .to_file_binary(vm.join("config.plist"))
            .unwrap();
        let f = VmFacts::read(vm).unwrap();
        assert_eq!(
            (f.rom_name.as_str(), f.seprom_name.as_str()),
            ("X.bin", DEFAULT_SEPROM)
        );

        // Garbage plist: defaults, like the script's silenced python.
        std::fs::write(vm.join("config.plist"), b"not a plist").unwrap();
        assert_eq!(VmFacts::read(vm).unwrap().rom_name, DEFAULT_ROM);
    }
}
