//! Xvfb lifecycle against a fake X server (a shell script that creates and, on SIGTERM,
//! removes its lock file and socket like a real X server does).

use std::path::{Path, PathBuf};
use std::time::Duration;

use macbox_core::DeviceBackend;
use macbox_electron::{inspect_x_lock, DisplayMode, ElectronBackend, ElectronBackendConfig, XLock};

mod common;

struct Dirs {
    _tmp: tempfile::TempDir,
    lock_dir: PathBuf,
    sock_dir: PathBuf,
    xvfb: PathBuf,
}

/// The fake server writes `%10d\n` (its pid) into `.X<n>-lock`, creates `X<n>`, and removes
/// both when it gets SIGTERM. SIGKILL leaves them behind, as with a real X server.
fn dirs() -> Dirs {
    let tmp = tempfile::tempdir().unwrap();
    let lock_dir = tmp.path().join("locks");
    let sock_dir = tmp.path().join("sockets");
    std::fs::create_dir_all(&lock_dir).unwrap();
    std::fs::create_dir_all(&sock_dir).unwrap();
    let xvfb = common::write_exec(
        &tmp.path().join("Xvfb"),
        &format!(
            "#!/bin/sh\n\
             n=\"${{1#:}}\"\n\
             lock=\"{l}/.X$n-lock\"; sock=\"{s}/X$n\"\n\
             [ -e \"$lock\" ] && exit 1\n\
             printf '%10d\\n' $$ > \"$lock\"\n\
             : > \"$sock\"\n\
             trap 'rm -f \"$lock\" \"$sock\"; exit 0' TERM\n\
             while :; do sleep 0.05; done\n",
            l = lock_dir.display(),
            s = sock_dir.display()
        ),
    );
    Dirs {
        _tmp: tmp,
        lock_dir,
        sock_dir,
        xvfb,
    }
}

fn backend(d: &Dirs) -> ElectronBackend {
    ElectronBackend::new(ElectronBackendConfig {
        display: DisplayMode::Xvfb,
        xvfb_program: d.xvfb.clone(),
        x11_lock_dir: d.lock_dir.clone(),
        x11_socket_dir: d.sock_dir.clone(),
        xvfb_first_display: 120,
        xvfb_max_tries: 5,
        xvfb_start_timeout: Duration::from_secs(5),
        kill_grace: Duration::from_secs(3),
        ..Default::default()
    })
}

async fn display_of(b: &ElectronBackend) -> String {
    let st = b.status().await.unwrap();
    st.detail
        .split_whitespace()
        .find(|w| w.starts_with(':') || w.contains(":12"))
        .unwrap_or(&st.detail)
        .to_string()
}

fn lock(d: &Dirs, n: u32) -> PathBuf {
    d.lock_dir.join(format!(".X{n}-lock"))
}

/// A pid that certainly does not exist any more.
fn dead_pid() -> i32 {
    let mut c = std::process::Command::new("true").spawn().unwrap();
    let pid = c.id() as i32;
    c.wait().unwrap();
    pid
}

fn write_lock(p: &Path, content: &str) {
    std::fs::write(p, content).unwrap();
}

#[tokio::test]
async fn shutdown_sigterms_xvfb_so_the_display_is_reused() {
    let d = dirs();
    for round in 0..3 {
        let b = backend(&d);
        b.boot().await.unwrap();
        assert!(
            lock(&d, 120).exists(),
            "round {round}: Xvfb :120 not started"
        );
        assert!(
            !lock(&d, 121).exists(),
            "round {round}: leaked a display: {}",
            display_of(&b).await
        );
        b.shutdown().await.unwrap();
        // SIGTERM let the server clean up after itself.
        assert!(!lock(&d, 120).exists(), "round {round}: lock left behind");
        assert!(!d.sock_dir.join("X120").exists());
    }
}

#[tokio::test]
async fn stale_lock_is_reclaimed_live_and_garbage_locks_are_skipped() {
    let d = dirs();
    // :120 stale (SIGKILLed server), :121 held by a live process, :122 unparsable.
    write_lock(&lock(&d, 120), &format!("{:>10}\n", dead_pid()));
    std::fs::write(d.sock_dir.join("X120"), "").unwrap();
    write_lock(&lock(&d, 121), &format!("{:>10}\n", std::process::id()));
    write_lock(&lock(&d, 122), "garbage\n");
    assert!(matches!(inspect_x_lock(&lock(&d, 120)), XLock::Stale(_)));
    assert_eq!(inspect_x_lock(&lock(&d, 121)), XLock::Busy);
    assert_eq!(inspect_x_lock(&lock(&d, 122)), XLock::Busy);
    assert_eq!(inspect_x_lock(&lock(&d, 123)), XLock::Free);
    write_lock(&lock(&d, 124), "0\n");
    assert_eq!(
        inspect_x_lock(&lock(&d, 124)),
        XLock::Busy,
        "pid 0 is our own process group"
    );

    let b = backend(&d);
    b.boot().await.unwrap();
    // The stale :120 was reclaimed (its lock now holds the new server's pid).
    let pid: i32 = std::fs::read_to_string(lock(&d, 120))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(pid > 0);
    assert_eq!(inspect_x_lock(&lock(&d, 120)), XLock::Busy);
    // The live and garbage locks were left alone.
    assert_eq!(
        std::fs::read_to_string(lock(&d, 121)).unwrap().trim(),
        std::process::id().to_string()
    );
    assert_eq!(std::fs::read_to_string(lock(&d, 122)).unwrap(), "garbage\n");
    b.shutdown().await.unwrap();
    assert!(!lock(&d, 120).exists());
}
