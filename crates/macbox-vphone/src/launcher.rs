//! Build the command that starts a vphone VM.
//!
//! Two launch modes ([`LaunchMode`]):
//!
//! - **Script** (default): run vphone-linux's `run-vphone.sh <vm-dir> [extra qemu args...]`,
//!   which reads its settings from the environment and appends its extra args verbatim to
//!   QEMU (vphone-linux run-vphone.sh:11-28,239-241).
//! - **Direct**: exec QEMU ourselves with the same arguments and environment the script would
//!   build ([`crate::direct`]), optionally with guest RAM in a memfd on every host.
//!
//! Neither mode has a `VphoneConfig` field yet, so they are chosen through the environment
//! of the macbox process (see [`LaunchOptions::from_env`]):
//!
//! | variable                | values                            | default  |
//! |-------------------------|-----------------------------------|----------|
//! | `MACBOX_VPHONE_LAUNCH`  | `script` / `direct`               | `script` |
//! | `MACBOX_VPHONE_MEMFD`   | `1`/`true`/`yes`/`on` or `0`/`false`/`no`/`off` | off |
//!
//! `MACBOX_VPHONE_MEMFD=1` requires `MACBOX_VPHONE_LAUNCH=direct` (run-vphone.sh picks the RAM
//! backend itself and a second `id=ram0` object would clash).
//!
//! Script-mode environment (also exported in Direct mode so QEMU sees the same environment):
//!
//! | env        | from                     | notes                                          |
//! |------------|--------------------------|------------------------------------------------|
//! | `MEM`      | `memory_mb` as `"<n>M"`  | passed to `-m`, `size=` and `numfmt --from=iec`|
//! | `SMP`      | `cpus`                   | QEMU gets `maxcpus = SMP + 1` for the SEP      |
//! | `ACCEL`    | resolved accel (`tcg` / `kvm`) | `auto` resolved by [`crate::caps::resolve_accel`] |
//! | `TB_SIZE`  | `tb_size_mb`             | TCG translation cache, MiB                     |
//! | `GFX`      | `gfx` (`1` / `0`)        |                                                |
//! | `WINDOW`   | always `0`               | headless                                       |
//! | `CID`      | `cid`                    | unique per running VM                          |
//! | `VSOCK`    | `vsock` (`uds` / `vhost`)|                                                |
//! | `VSOCK_DIR`| `vsock_dir`              | where `<cid>.sock` lives in uds mode           |
//!
//! Extra args: `-qmp unix:<qmp_socket>,server,nowait`, then `-nic user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:<wda_port>-:8100` when a WDA
//! port is set (critic.md; vphone-ios-runner ci/vphone-ci-run.sh:143-147), then
//! `extra_qemu_args`.
//!
//! `-loadvm` is never passed. QEMU internal snapshots need every writable block device to
//! support snapshots, but run-vphone.sh always attaches raw writable drives (nvram.bin as
//! pflash and as `aux-pci`, and SEPStorage; run-vphone.sh:67,76,82), so `-loadvm` would make
//! QEMU exit at startup (docs/research/vphone-linux.md:57,82). Process-level checkpoints
//! through CRIU are in [`crate::criu`].

use std::path::PathBuf;

use macbox_core::{Accel, Error, Result, VphoneConfig, VsockMode};
use tokio::process::Command;

use crate::caps::{self, HostCaps};
use crate::direct::{self, DirectHost, VmFacts};

/// Guest TCP port WebDriverAgent listens on (`USE_PORT`).
pub const WDA_GUEST_PORT: u16 = 8100;
/// Selects [`LaunchMode`] (`script` | `direct`).
pub const ENV_LAUNCH: &str = "MACBOX_VPHONE_LAUNCH";
/// Puts guest RAM in a sealed memfd on every host (Direct mode only).
pub const ENV_MEMFD: &str = "MACBOX_VPHONE_MEMFD";

/// How the VM is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaunchMode {
    /// `run-vphone.sh` (the default).
    #[default]
    Script,
    /// QEMU exec'd directly with run-vphone.sh's arguments ([`crate::direct`]).
    Direct,
}

/// Launch options that have no `VphoneConfig` field (yet).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LaunchOptions {
    /// Script or Direct.
    pub mode: LaunchMode,
    /// Guest RAM in `memory-backend-memfd` on every host (Direct mode, `gfx = true`).
    pub memfd: bool,
}

impl LaunchOptions {
    /// Read [`ENV_LAUNCH`] and [`ENV_MEMFD`] from the process environment.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Read the options through `lookup`. Unknown values are [`Error::Config`].
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let mode = match lookup(ENV_LAUNCH)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "" | "script" => LaunchMode::Script,
            "direct" => LaunchMode::Direct,
            other => {
                return Err(Error::Config(format!(
                    "{ENV_LAUNCH}={other:?}: expected \"script\" or \"direct\""
                )))
            }
        };
        let memfd = match lookup(ENV_MEMFD)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "" | "0" | "false" | "no" | "off" => false,
            "1" | "true" | "yes" | "on" => true,
            other => {
                return Err(Error::Config(format!(
                    "{ENV_MEMFD}={other:?}: expected 1 or 0"
                )))
            }
        };
        if memfd && mode == LaunchMode::Script {
            return Err(Error::Config(format!(
                "{ENV_MEMFD}=1 needs {ENV_LAUNCH}=direct: run-vphone.sh chooses the RAM backend \
                 itself (memfd only on 16 KiB-page hosts, run-vphone.sh:113-130)"
            )));
        }
        Ok(LaunchOptions { mode, memfd })
    }
}

/// Everything needed to start the VM: the command plus the filesystem side effects the
/// script would perform itself (Direct mode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    /// Mode this plan was built for.
    pub mode: LaunchMode,
    /// Program to exec (`run-vphone.sh`, QEMU, or `taskset`).
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// Environment variables to set, in order.
    pub env: Vec<(String, String)>,
    /// Environment variables to remove.
    pub env_remove: Vec<String>,
    /// Working directory (`vphone_dir`).
    pub current_dir: PathBuf,
    /// Directories to create before spawning (Direct mode: `VSOCK_DIR`, census dir).
    pub create_dirs: Vec<PathBuf>,
    /// Stale files to remove before spawning (Direct mode, vhost: `<VSOCK_DIR>/<CID>.sock`).
    pub remove_files: Vec<PathBuf>,
    /// The QEMU binary (Direct mode), to check it exists before spawning.
    pub qemu: Option<PathBuf>,
    /// The resolved accelerator.
    pub accel: Accel,
    /// Why that accelerator was chosen.
    pub accel_reason: String,
}

impl LaunchPlan {
    /// Perform the side effects (mkdir, remove stale vhost socket). Idempotent.
    pub fn prepare(&self) -> Result<()> {
        for d in &self.create_dirs {
            std::fs::create_dir_all(d)
                .map_err(|e| Error::Config(format!("cannot create {}: {e}", d.display())))?;
        }
        for f in &self.remove_files {
            match std::fs::remove_file(f) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(Error::Config(format!("cannot remove {}: {e}", f.display()))),
            }
        }
        Ok(())
    }

    /// The (not yet spawned) command. stdio and session setup are left to the caller.
    pub fn command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args);
        for k in &self.env_remove {
            cmd.env_remove(k);
        }
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        cmd.current_dir(&self.current_dir);
        cmd
    }
}

/// The launcher script inside `vphone_dir`.
pub fn script_path(cfg: &VphoneConfig) -> PathBuf {
    cfg.vphone_dir.join("run-vphone.sh")
}

/// Environment variables for `run-vphone.sh`, in a stable order. `accel` must already be
/// resolved ([`Accel::Auto`] is treated as TCG, the safe choice).
pub fn launch_env(cfg: &VphoneConfig, accel: Accel) -> Vec<(String, String)> {
    let accel = match accel {
        Accel::Kvm => "kvm",
        Accel::Tcg | Accel::Auto => "tcg",
    };
    let vsock = match cfg.vsock {
        VsockMode::Uds => "uds",
        VsockMode::Vhost => "vhost",
    };
    vec![
        ("MEM".into(), format!("{}M", cfg.memory_mb)),
        ("SMP".into(), cfg.cpus.to_string()),
        ("ACCEL".into(), accel.into()),
        ("TB_SIZE".into(), cfg.tb_size_mb.to_string()),
        ("GFX".into(), if cfg.gfx { "1" } else { "0" }.into()),
        ("WINDOW".into(), "0".into()),
        ("CID".into(), cfg.cid.to_string()),
        ("VSOCK".into(), vsock.into()),
        (
            "VSOCK_DIR".into(),
            cfg.vsock_dir.to_string_lossy().into_owned(),
        ),
    ]
}

/// Positional + extra arguments for `run-vphone.sh`. `cfg.snapshot` is ignored (see the
/// module docs: internal snapshots cannot work with vphone's raw writable drives).
pub fn launch_args(cfg: &VphoneConfig) -> Vec<String> {
    let mut args = vec![
        cfg.vm_dir.to_string_lossy().into_owned(),
        "-qmp".into(),
        format!("unix:{},server,nowait", cfg.qmp_socket.to_string_lossy()),
    ];
    if let Some(port) = cfg.wda_port {
        args.push("-nic".into());
        args.push(format!(
            "user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:{port}-:{WDA_GUEST_PORT}"
        ));
    }
    args.extend(cfg.extra_qemu_args.iter().cloned());
    args
}

/// Script-mode plan (pure).
pub fn script_plan(cfg: &VphoneConfig, accel: Accel, accel_reason: String) -> LaunchPlan {
    LaunchPlan {
        mode: LaunchMode::Script,
        program: script_path(cfg),
        args: launch_args(cfg),
        env: launch_env(cfg, accel),
        env_remove: Vec::new(),
        current_dir: cfg.vphone_dir.clone(),
        create_dirs: Vec::new(),
        remove_files: Vec::new(),
        qemu: None,
        accel,
        accel_reason,
    }
}

/// Build the launch plan for `cfg` on a host with `caps`: resolve the accelerator
/// ([`caps::require_accel`]), then build a Script or Direct plan. Direct mode reads the VM
/// bundle ([`VmFacts::read`]) and host facts ([`DirectHost::detect`]).
pub fn plan(cfg: &VphoneConfig, opts: &LaunchOptions, caps: &HostCaps) -> Result<LaunchPlan> {
    let (accel, reason) = caps::require_accel(cfg, caps)?;
    tracing::info!(accel = ?accel, reason = %reason, mode = ?opts.mode, "vphone launch");
    match opts.mode {
        LaunchMode::Script => {
            if opts.memfd {
                return Err(Error::Config(format!(
                    "{ENV_MEMFD}=1 needs {ENV_LAUNCH}=direct"
                )));
            }
            Ok(script_plan(cfg, accel, reason))
        }
        LaunchMode::Direct => {
            let vm = VmFacts::read(&cfg.vm_dir)?;
            let host = DirectHost::detect(caps.page_size);
            direct::direct_plan(
                cfg,
                accel,
                reason,
                &vm,
                &host,
                &|k| std::env::var(k).ok(),
                opts.memfd,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::path::Path;

    fn cfg() -> VphoneConfig {
        VphoneConfig {
            vphone_dir: "/opt/vphone-linux".into(),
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
            snapshot: Some("ready".into()),
            wda_port: None,
            extra_qemu_args: vec![],
            boot_timeout_secs: 10,
        }
    }

    #[test]
    fn env_vars() {
        let env = launch_env(&cfg(), Accel::Tcg);
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("MEM"), Some("4096M"));
        assert_eq!(get("SMP"), Some("4"));
        assert_eq!(get("ACCEL"), Some("tcg"));
        assert_eq!(get("TB_SIZE"), Some("1024"));
        assert_eq!(get("GFX"), Some("1"));
        assert_eq!(get("WINDOW"), Some("0"));
        assert_eq!(get("CID"), Some("5"));
        assert_eq!(get("VSOCK"), Some("uds"));
        assert_eq!(get("VSOCK_DIR"), Some("/run/vs"));

        let mut c = cfg();
        c.accel = Accel::Kvm;
        c.vsock = VsockMode::Vhost;
        c.gfx = false;
        let env = launch_env(&c, Accel::Kvm);
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(get("ACCEL").as_deref(), Some("kvm"));
        assert_eq!(get("VSOCK").as_deref(), Some("vhost"));
        assert_eq!(get("GFX").as_deref(), Some("0"));
    }

    #[test]
    fn args_minimal() {
        assert_eq!(
            launch_args(&cfg()),
            vec!["/vm", "-qmp", "unix:/run/qmp.sock,server,nowait"]
        );
    }

    #[test]
    fn args_full() {
        let mut c = cfg();
        c.wda_port = Some(8300);
        c.extra_qemu_args = vec!["-D".into(), "/tmp/q.log".into()];
        assert_eq!(
            launch_args(&c),
            vec![
                "/vm",
                "-qmp",
                "unix:/run/qmp.sock,server,nowait",
                "-nic",
                "user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:8300-:8100",
                "-D",
                "/tmp/q.log",
            ]
        );
    }

    #[test]
    fn never_loadvm_even_with_snapshot_configured() {
        // Regression: -loadvm made QEMU exit at startup because vphone's nvram/SEPStorage
        // drives are raw and writable.
        let c = cfg();
        assert_eq!(c.snapshot.as_deref(), Some("ready"));
        assert!(!launch_args(&c).iter().any(|a| a == "-loadvm"));
    }

    #[test]
    fn auto_never_exported_and_resolved_by_caps() {
        let env = launch_env(&cfg(), Accel::Auto);
        assert!(env.contains(&("ACCEL".into(), "tcg".into())));
        let mut c = cfg();
        c.accel = Accel::Auto;
        let p = plan(&c, &LaunchOptions::default(), &crate::caps::tests::m1()).unwrap();
        assert_eq!(p.accel, Accel::Kvm);
        assert!(p.env.contains(&("ACCEL".into(), "kvm".into())));
        let p = plan(&c, &LaunchOptions::default(), &crate::caps::tests::x86()).unwrap();
        assert_eq!(p.accel, Accel::Tcg);
        assert!(p.env.contains(&("ACCEL".into(), "tcg".into())));
        assert!(p.accel_reason.contains("TCG because"));
        // Explicit kvm on an unpatched host is refused instead of silently degraded.
        c.accel = Accel::Kvm;
        assert!(plan(&c, &LaunchOptions::default(), &crate::caps::tests::x86()).is_err());
    }

    #[test]
    fn launch_options_from_env() {
        let opts = |l: Option<&str>, m: Option<&str>| {
            LaunchOptions::from_lookup(|k| match k {
                ENV_LAUNCH => l.map(str::to_string),
                ENV_MEMFD => m.map(str::to_string),
                _ => None,
            })
        };
        assert_eq!(opts(None, None).unwrap(), LaunchOptions::default());
        assert_eq!(
            opts(Some("script"), Some("0")).unwrap(),
            LaunchOptions::default()
        );
        assert_eq!(
            opts(Some(" Direct "), Some("1")).unwrap(),
            LaunchOptions {
                mode: LaunchMode::Direct,
                memfd: true
            }
        );
        assert!(!opts(Some("direct"), None).unwrap().memfd);
        assert!(matches!(opts(Some("fast"), None), Err(Error::Config(_))));
        assert!(matches!(opts(None, Some("maybe")), Err(Error::Config(_))));
        // memfd cannot be honoured through run-vphone.sh.
        assert!(matches!(opts(None, Some("1")), Err(Error::Config(_))));
        assert!(matches!(
            opts(Some("script"), Some("yes")),
            Err(Error::Config(_))
        ));
    }

    #[test]
    fn script_plan_shape() {
        let p = script_plan(&cfg(), Accel::Tcg, "configured".into());
        assert_eq!(p.mode, LaunchMode::Script);
        assert_eq!(p.program, PathBuf::from("/opt/vphone-linux/run-vphone.sh"));
        assert_eq!(p.args, launch_args(&cfg()));
        assert_eq!(p.env, launch_env(&cfg(), Accel::Tcg));
        assert!(p.create_dirs.is_empty() && p.remove_files.is_empty() && p.qemu.is_none());
        let cmd = p.command();
        let std = cmd.as_std();
        assert_eq!(
            std.get_program(),
            OsStr::new("/opt/vphone-linux/run-vphone.sh")
        );
        assert_eq!(std.get_args().next(), Some(OsStr::new("/vm")));
        assert_eq!(std.get_current_dir(), Some(Path::new("/opt/vphone-linux")));
        let envs: Vec<_> = std.get_envs().collect();
        assert!(envs.contains(&(OsStr::new("MEM"), Some(OsStr::new("4096M")))));
        assert!(envs.contains(&(OsStr::new("WINDOW"), Some(OsStr::new("0")))));
    }

    #[test]
    fn direct_plan_through_plan_reads_bundle_and_prepares() {
        let root = tempfile::tempdir().unwrap();
        let vm = root.path().join("vm");
        std::fs::create_dir_all(&vm).unwrap();
        std::fs::write(vm.join("ecid"), "0xAB\n").unwrap();
        let mut c = cfg();
        c.vm_dir = vm.clone();
        c.vphone_dir = root.path().join("vl");
        c.vsock_dir = root.path().join("vs");
        c.gfx = false;
        let opts = LaunchOptions {
            mode: LaunchMode::Direct,
            memfd: true,
        };
        let p = plan(&c, &opts, &crate::caps::tests::x86()).unwrap();
        assert_eq!(p.mode, LaunchMode::Direct);
        assert!(p
            .args
            .iter()
            .any(|a| a.starts_with("vresearch101,ecid=0xAB,")));
        assert_eq!(p.create_dirs, vec![root.path().join("vs")]);
        p.prepare().unwrap();
        assert!(root.path().join("vs").is_dir());
        p.prepare().unwrap(); // idempotent

        let removed = root.path().join("stale.sock");
        std::fs::write(&removed, b"").unwrap();
        let p2 = LaunchPlan {
            remove_files: vec![removed.clone(), root.path().join("absent.sock")],
            ..p
        };
        p2.prepare().unwrap();
        assert!(!removed.exists());
        if std::env::var_os("QEMU").is_none() {
            assert_eq!(
                p2.qemu,
                Some(root.path().join("vl/qemu/build/qemu-system-aarch64"))
            );
        }
        assert_eq!(
            p2.command().as_std().get_current_dir(),
            Some(c.vphone_dir.as_path())
        );
    }
}
