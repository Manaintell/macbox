//! SimctlBackend tests against MockRunner: exact argv and real-shaped fixtures.

use std::path::Path;

use macbox_core::{
    Artifact, DeviceBackend, Error, ImageFormat, LogQuery, Platform, Point, RemoteConfig, Swipe,
};

use crate::mock::MockRunner;
use crate::runner::CommandOutput;
use crate::simctl::tests::{list_with_state, with_booted, LIST_JSON, LOG_NDJSON};
use crate::SimctlBackend;

const U2: &str = "22222222-2222-2222-2222-222222222222";
const U1: &str = "11111111-1111-1111-1111-111111111111";

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn list() -> Vec<String> {
    v(&["xcrun", "simctl", "list", "devices", "--json"])
}

fn backend(sim: Option<&str>) -> (SimctlBackend, MockRunner) {
    let mock = MockRunner::new();
    let b = SimctlBackend::with_runner(
        Box::new(mock.clone()),
        sim.map(String::from),
        "/r/macbox/".into(),
    );
    (b, mock)
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut p = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    p.extend_from_slice(&w.to_be_bytes());
    p.extend_from_slice(&h.to_be_bytes());
    p.extend_from_slice(&[8, 6, 0, 0, 0]);
    p
}

#[tokio::test]
async fn boot_by_name_boots_and_waits() {
    let (b, m) = backend(Some("iPhone 15"));
    assert_eq!(b.name(), "remote-sim");
    assert_eq!(b.remote_dir(), "/r/macbox");
    m.push(CommandOutput::ok(LIST_JSON));
    b.boot().await.unwrap();
    assert_eq!(
        m.argvs(),
        vec![
            list(),
            v(&["xcrun", "simctl", "boot", U2]),
            v(&["xcrun", "simctl", "bootstatus", U2, "-b"]),
        ]
    );
    // Resolved UDID is reused for later operations.
    m.push(CommandOutput::ok(""));
    b.launch("com.example.App").await.unwrap();
    assert_eq!(
        m.argvs().last().unwrap(),
        &v(&["xcrun", "simctl", "launch", U2, "com.example.App"])
    );
}

#[tokio::test]
async fn boot_already_booted_skips_boot() {
    let (b, m) = backend(None);
    m.push(CommandOutput::ok(with_booted(U1)));
    b.boot().await.unwrap();
    assert_eq!(
        m.argvs(),
        vec![list(), v(&["xcrun", "simctl", "bootstatus", U1, "-b"])]
    );
}

#[tokio::test]
async fn boot_tolerates_concurrent_boot() {
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    m.push(CommandOutput::fail(
        149,
        "Unable to boot device in current state: Booted",
    ));
    m.push(CommandOutput::ok(with_booted(U2)));
    b.boot().await.unwrap();
    assert_eq!(m.argvs().len(), 4);
    assert_eq!(
        m.argvs()[3],
        v(&["xcrun", "simctl", "bootstatus", U2, "-b"])
    );
}

#[tokio::test]
async fn boot_failure_surfaces() {
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    m.push(CommandOutput::fail(1, "runtime is unavailable"));
    m.push(CommandOutput::ok(LIST_JSON));
    match b.boot().await {
        Err(Error::Process {
            stderr,
            code,
            command,
        }) => {
            assert_eq!(code, Some(1));
            assert!(stderr.contains("runtime is unavailable"));
            assert!(command.contains("simctl boot"));
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn unknown_simulator_and_list_errors() {
    let (b, m) = backend(Some("iPhone 99"));
    m.push(CommandOutput::ok(LIST_JSON));
    assert!(matches!(b.boot().await, Err(Error::NotFound(_))));
    m.push(CommandOutput::fail(
        72,
        "xcrun: error: unable to find utility \"simctl\"",
    ));
    assert!(matches!(
        b.boot().await,
        Err(Error::Process { code: Some(72), .. })
    ));
    m.push(CommandOutput::ok("garbage"));
    assert!(matches!(b.boot().await, Err(Error::Protocol(_))));
}

#[tokio::test]
async fn status_does_not_boot() {
    let (b, m) = backend(Some("iPhone 15"));
    m.push(CommandOutput::ok(LIST_JSON));
    let s = b.status().await.unwrap();
    assert!(!s.ready);
    assert_eq!(s.platform, Platform::Ios);
    assert!(
        s.detail.contains(U2) && s.detail.contains("Shutdown"),
        "{}",
        s.detail
    );
    m.push(CommandOutput::ok(with_booted(U2)));
    assert!(b.status().await.unwrap().ready);
    let (b, m) = backend(Some("Nope"));
    m.push(CommandOutput::ok(LIST_JSON));
    assert!(!b.status().await.unwrap().ready);
    assert!(m.argvs().iter().all(|a| a == &list()));
}

/// Assert `argv` is the private-workdir creation under /r/macbox and return the new dir.
fn assert_op_dir(argv: &[String], stem: &str) -> String {
    assert_eq!(&argv[..2], &v(&["sh", "-c"])[..], "{argv:?}");
    assert!(
        argv[2].contains("-O \"$d\""),
        "ownership check: {}",
        argv[2]
    );
    assert!(argv[2].contains("mkdir -m 700"), "{}", argv[2]);
    assert_eq!(argv[3], "sh");
    assert_eq!(argv[4], "/r/macbox");
    let sub = &argv[5];
    assert!(
        sub.starts_with(&format!("macbox-{stem}-")) && sub.ends_with(".d"),
        "{sub}"
    );
    format!("/r/macbox/{sub}")
}

#[tokio::test]
async fn install_app_uploads_into_private_dir_then_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("Example.app");
    std::fs::create_dir(&app).unwrap();
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    let art = Artifact {
        path: app.clone(),
        platform: Platform::Ios,
        bundle_id: None,
        signed: false,
    };
    b.install(&art).await.unwrap();
    let a = m.argvs();
    assert_eq!(a.len(), 4, "{a:?}");
    assert_eq!(a[0], list());
    let work = assert_op_dir(&a[1], "install");
    let staged = format!("{work}/Example.app");
    assert_eq!(m.uploads(), vec![(app.clone(), staged.clone())]);
    assert_eq!(a[2], v(&["xcrun", "simctl", "install", U2, &staged]));
    assert_eq!(m.calls()[2].timeout.as_secs(), 300);
    // .app uploads are cleaned up too (whole private dir).
    assert_eq!(a[3], v(&["rm", "-rf", &work]));
}

#[tokio::test]
async fn concurrent_same_name_installs_use_distinct_paths() {
    // Regression: two installs of `App.app` used to share `/r/macbox/App.app`.
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("App.app");
    std::fs::create_dir(&app).unwrap();
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    let art = Artifact {
        path: app,
        platform: Platform::Ios,
        bundle_id: None,
        signed: false,
    };
    let (r1, r2) = tokio::join!(b.install(&art), b.install(&art));
    r1.unwrap();
    r2.unwrap();
    let ups = m.uploads();
    assert_eq!(ups.len(), 2);
    assert_ne!(ups[0].1, ups[1].1);
    assert!(ups.iter().all(|(_, r)| r.ends_with("/App.app")));
}

#[tokio::test]
async fn workdir_refused_when_not_owned() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("Example.app");
    std::fs::create_dir(&app).unwrap();
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    m.push(CommandOutput::fail(
        3,
        "macbox: /r/macbox is a symlink or not a directory owned by me",
    ));
    let r = b
        .install(&Artifact {
            path: app,
            platform: Platform::Ios,
            bundle_id: None,
            signed: false,
        })
        .await;
    assert!(matches!(r, Err(Error::Process { .. })), "{r:?}");
    assert!(m.uploads().is_empty());
    assert_eq!(m.argvs().len(), 2);
}

#[tokio::test]
async fn install_app_local_uses_path_directly() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("Example.app");
    std::fs::create_dir(&app).unwrap();
    let mock = MockRunner::new().sharing_filesystem(true);
    let b = SimctlBackend::with_runner(Box::new(mock.clone()), Some(U2.into()), "/r".into());
    assert_eq!(b.name(), "local-sim");
    mock.push(CommandOutput::ok(LIST_JSON));
    b.install(&Artifact {
        path: app.clone(),
        platform: Platform::Ios,
        bundle_id: None,
        signed: true,
    })
    .await
    .unwrap();
    assert!(mock.uploads().is_empty());
    assert_eq!(mock.argvs().len(), 2);
    assert_eq!(
        mock.argvs()[1],
        v(&["xcrun", "simctl", "install", U2, app.to_str().unwrap()])
    );
}

#[tokio::test]
async fn install_ipa_extracts_payload() {
    let dir = tempfile::tempdir().unwrap();
    let ipa = dir.path().join("Example.ipa");
    std::fs::write(&ipa, b"PK\x03\x04").unwrap();
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON)); // list
    m.push(CommandOutput::ok("")); // workdir
    m.push(CommandOutput::ok("")); // unzip
    m.push(CommandOutput::ok("Example.app\n")); // ls
    b.install(&Artifact {
        path: ipa.clone(),
        platform: Platform::Ios,
        bundle_id: None,
        signed: true,
    })
    .await
    .unwrap();
    let a = m.argvs();
    assert_eq!(a.len(), 6, "{a:?}");
    let work = assert_op_dir(&a[1], "install");
    let staged = format!("{work}/Example.ipa");
    let extract = format!("{work}/ipa");
    assert_eq!(m.uploads(), vec![(ipa, staged.clone())]);
    assert_eq!(a[2], v(&["unzip", "-q", "-o", &staged, "-d", &extract]));
    assert_eq!(a[3], v(&["ls", "-1", &format!("{extract}/Payload")]));
    assert_eq!(
        a[4],
        v(&[
            "xcrun",
            "simctl",
            "install",
            U2,
            &format!("{extract}/Payload/Example.app")
        ])
    );
    assert_eq!(a[5], v(&["rm", "-rf", &work]));
}

#[tokio::test]
async fn install_ipa_without_app_fails_and_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let ipa = dir.path().join("Bad.ipa");
    std::fs::write(&ipa, b"PK").unwrap();
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    m.push(CommandOutput::ok(""));
    m.push(CommandOutput::ok(""));
    m.push(CommandOutput::ok("README\n"));
    let r = b
        .install(&Artifact {
            path: ipa,
            platform: Platform::Ios,
            bundle_id: None,
            signed: true,
        })
        .await;
    assert!(matches!(r, Err(Error::NotFound(_))), "{r:?}");
    let a = m.argvs();
    let work = assert_op_dir(&a[1], "install");
    // Regression: the extraction dir (inside `work`) is removed on failure too.
    assert_eq!(a.last().unwrap(), &v(&["rm", "-rf", &work]));
}

#[tokio::test]
async fn install_ipa_unzip_failure_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let ipa = dir.path().join("Corrupt.ipa");
    std::fs::write(&ipa, b"PK").unwrap();
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    m.push(CommandOutput::ok(""));
    m.push(CommandOutput::fail(9, "unzip: bad zipfile"));
    let r = b
        .install(&Artifact {
            path: ipa,
            platform: Platform::Ios,
            bundle_id: None,
            signed: true,
        })
        .await;
    assert!(matches!(r, Err(Error::Process { .. })), "{r:?}");
    let a = m.argvs();
    let work = assert_op_dir(&a[1], "install");
    assert_eq!(a.last().unwrap(), &v(&["rm", "-rf", &work]));
}

#[tokio::test]
async fn relative_remote_dir_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("Example.app");
    std::fs::create_dir(&app).unwrap();
    let mock = MockRunner::new();
    let b = SimctlBackend::with_runner(Box::new(mock.clone()), Some(U2.into()), "~/macbox".into());
    mock.push(CommandOutput::ok(LIST_JSON));
    let r = b
        .install(&Artifact {
            path: app,
            platform: Platform::Ios,
            bundle_id: None,
            signed: false,
        })
        .await;
    assert!(matches!(r, Err(Error::Config(_))), "{r:?}");
    assert!(mock.uploads().is_empty());
}

#[tokio::test]
async fn stale_cached_udid_is_re_resolved() {
    // Regression: after the simulator is recreated under the same name its UDID changes;
    // the cached UDID must not pin the backend to a device that no longer exists.
    let (b, m) = backend(Some("iPhone 15"));
    m.push(CommandOutput::ok(LIST_JSON));
    let first = b.device().await.unwrap();
    let old = first.udid.clone();
    let new_udid = "99999999-9999-9999-9999-999999999999";
    m.push(CommandOutput::ok(LIST_JSON.replace(&old, new_udid)));
    let again = b.device().await.unwrap();
    assert_eq!(again.udid, new_udid);
    m.push(CommandOutput::ok(LIST_JSON.replace(&old, new_udid)));
    let st = b.status().await.unwrap();
    assert!(st.detail.contains(new_udid), "{}", st.detail);
}

#[tokio::test]
async fn install_rejects_bad_artifacts() {
    let dir = tempfile::tempdir().unwrap();
    let (b, m) = backend(None);
    let mac = Artifact {
        path: dir.path().join("X.app"),
        platform: Platform::Macos,
        bundle_id: None,
        signed: false,
    };
    assert!(matches!(
        b.install(&mac).await,
        Err(Error::Unsupported { .. })
    ));
    let bin = dir.path().join("tool");
    std::fs::write(&bin, "x").unwrap();
    assert!(matches!(
        b.install(&Artifact {
            path: bin,
            platform: Platform::Ios,
            bundle_id: None,
            signed: false
        })
        .await,
        Err(Error::Config(_))
    ));
    let missing = Artifact {
        path: dir.path().join("Missing.app"),
        platform: Platform::Ios,
        bundle_id: None,
        signed: false,
    };
    assert!(matches!(b.install(&missing).await, Err(Error::NotFound(_))));
    assert!(m.argvs().is_empty());
}

#[tokio::test]
async fn terminate_is_idempotent() {
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    m.push(CommandOutput::fail(
        3,
        "An error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=164):\nfound nothing to terminate",
    ));
    b.terminate("com.example.App").await.unwrap();
    assert_eq!(
        m.argvs()[1],
        v(&["xcrun", "simctl", "terminate", U2, "com.example.App"])
    );
    m.push(CommandOutput::fail(1, "Invalid device"));
    assert!(b.terminate("com.example.App").await.is_err());
}

#[tokio::test]
async fn screenshot_from_stdout() {
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    m.push(CommandOutput::ok(png(1179, 2556)));
    let s = b.screenshot().await.unwrap();
    assert_eq!(
        (s.format, s.width, s.height),
        (ImageFormat::Png, 1179, 2556)
    );
    assert_eq!(
        m.argvs()[1],
        v(&["xcrun", "simctl", "io", U2, "screenshot", "--type=png", "-"])
    );
}

#[tokio::test]
async fn screenshot_falls_back_to_file() {
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    m.push(CommandOutput::fail(1, "Error: unrecognized file path '-'"));
    m.push(CommandOutput::ok("")); // workdir
    m.push(CommandOutput::ok("Wrote screenshot to: x")); // screenshot to file
    m.push(CommandOutput::ok(png(390, 844))); // cat
    let s = b.screenshot().await.unwrap();
    assert_eq!((s.width, s.height), (390, 844));
    let a = m.argvs();
    let work = assert_op_dir(&a[2], "screenshot");
    let path = format!("{work}/screenshot.png");
    assert_eq!(
        a[3],
        v(&[
            "xcrun",
            "simctl",
            "io",
            U2,
            "screenshot",
            "--type=png",
            &path
        ])
    );
    assert_eq!(a[4], v(&["cat", &path]));
    assert_eq!(a[5], v(&["rm", "-rf", &work]));

    // Success but non-PNG stdout also falls back; non-PNG file data is a protocol error.
    m.push(CommandOutput::ok("not an image"));
    m.push(CommandOutput::ok(""));
    m.push(CommandOutput::ok(""));
    m.push(CommandOutput::ok("still not"));
    assert!(matches!(b.screenshot().await, Err(Error::Protocol(_))));
}

#[tokio::test]
async fn logs_builds_argv_and_parses() {
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    m.push(CommandOutput::ok(LOG_NDJSON));
    let q = LogQuery {
        process: Some("Example".into()),
        seconds: 4.5,
        limit: 1,
    };
    let lines = b.logs(&q).await.unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].message, "boom \"quoted\"");
    assert_eq!(
        m.argvs()[1],
        v(&[
            "xcrun",
            "simctl",
            "spawn",
            U2,
            "log",
            "show",
            "--last",
            "5",
            "--style",
            "ndjson",
            "--predicate",
            "process == \"Example\""
        ])
    );
}

#[tokio::test]
async fn shutdown_idempotent() {
    let (b, m) = backend(Some(U2));
    m.push(CommandOutput::ok(LIST_JSON));
    b.shutdown().await.unwrap();
    assert_eq!(m.argvs(), vec![list()]);
    m.push(CommandOutput::ok(with_booted(U2)));
    b.shutdown().await.unwrap();
    assert_eq!(m.argvs()[2], v(&["xcrun", "simctl", "shutdown", U2]));
    // Failure while the device is shutting down anyway is tolerated only if it ends Shutdown.
    m.push(CommandOutput::ok(list_with_state(U2, "Booted")));
    m.push(CommandOutput::fail(
        149,
        "Unable to shutdown device in current state: Shutdown",
    ));
    m.push(CommandOutput::ok(LIST_JSON));
    b.shutdown().await.unwrap();
    m.push(CommandOutput::ok(list_with_state(U2, "Booted")));
    m.push(CommandOutput::fail(1, "boom"));
    m.push(CommandOutput::ok(list_with_state(U2, "Booted")));
    assert!(b.shutdown().await.is_err());
}

#[tokio::test]
async fn interaction_is_unsupported_with_wda_hint() {
    let (b, m) = backend(None);
    let p = Point { x: 1.0, y: 2.0 };
    let errs = vec![
        b.tap(p).await.unwrap_err(),
        b.swipe(Swipe {
            from: p,
            to: p,
            duration: 0.1,
        })
        .await
        .unwrap_err(),
        b.type_text("hi").await.unwrap_err(),
        b.ui_tree().await.unwrap_err(),
        b.press_button("home").await.unwrap_err(),
        b.press_button("volume-up").await.unwrap_err(),
    ];
    for e in errs {
        match e {
            Error::Unsupported { backend, operation } => {
                assert_eq!(backend, "remote-sim");
                assert!(
                    operation.contains("WDA") || operation.contains("WebDriverAgent"),
                    "{operation}"
                );
            }
            other => panic!("{other:?}"),
        }
    }
    match b.tap(p).await.unwrap_err() {
        Error::Unsupported { operation, .. } => {
            assert!(operation.contains("cannot inject touches"))
        }
        other => panic!("{other:?}"),
    }
    assert!(
        m.argvs().is_empty(),
        "no commands are run for unsupported operations"
    );
}

#[test]
fn ssh_constructor() {
    assert!(matches!(
        SimctlBackend::ssh(RemoteConfig::default()),
        Err(Error::Config(_))
    ));
    let b = SimctlBackend::ssh(RemoteConfig {
        host: Some("ci@mac-mini".into()),
        simulator: Some("iPhone 17".into()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(b.name(), "remote-sim");
    assert_eq!(b.remote_dir(), "/tmp/macbox");
    assert!(matches!(
        SimctlBackend::ssh(RemoteConfig {
            host: Some("ci@mac-mini".into()),
            remote_dir: "~/macbox".into(),
            ..Default::default()
        }),
        Err(Error::Config(_))
    ));
    let local = SimctlBackend::local(None);
    assert_eq!(local.name(), "local-sim");
    assert!(Path::new(local.remote_dir()).ends_with("macbox"));
}

// ---- accessibility-cli helper ----

const AX: &str = "/opt/axcli/accessibility-cli";

fn ax_backend(setting: crate::AxCliSetting) -> (SimctlBackend, MockRunner) {
    let (b, m) = backend(Some(U2));
    (b.with_axcli(setting), m)
}

/// Queue a successful probe and the device listing.
fn ax_found(m: &MockRunner) {
    m.push(CommandOutput::ok(format!("{AX}\n")));
    m.push(CommandOutput::ok(LIST_JSON));
}

fn ax(rest: &[&str]) -> Vec<String> {
    let mut a = v(&[AX, "--platform", "ios", "--udid", U2]);
    a.extend(v(rest));
    a
}

#[tokio::test]
async fn axcli_probe_argv_and_caching() {
    let (b, m) = ax_backend(crate::AxCliSetting::Path(AX.into()));
    ax_found(&m);
    m.push(CommandOutput::ok(
        "HID tap at (10, 20)...\nHID tap successful!\n",
    ));
    b.tap(Point { x: 10.0, y: 20.0 }).await.unwrap();
    let a = m.argvs();
    assert_eq!(&a[0][..2], &v(&["sh", "-c"])[..]);
    assert_eq!(a[0][3..], v(&["sh", AX]));
    assert_eq!(a[1], list());
    assert_eq!(a[2], ax(&["--hid-tap=10,20"]));
    // Path and UDID are cached: the second tap runs one command.
    b.tap(Point { x: 1.5, y: -2.0 }).await.unwrap();
    let a = m.argvs();
    assert_eq!(a.len(), 4);
    assert_eq!(a[3], ax(&["--hid-tap=1.5,-2"]));
}

#[tokio::test]
async fn axcli_auto_probes_name_and_missing_is_unsupported_with_hint() {
    let (b, m) = ax_backend(crate::AxCliSetting::Auto);
    m.push(CommandOutput::fail(1, ""));
    let e = b.ui_tree().await.unwrap_err();
    assert_eq!(m.argvs()[0].last().unwrap(), "accessibility-cli");
    match e {
        Error::Unsupported { operation, .. } => {
            assert!(
                operation.contains("not found in the target's PATH"),
                "{operation}"
            );
            assert!(operation.contains("MACBOX_AXCLI"), "{operation}");
            assert!(
                operation.contains("bf169cfc76e3ef0d1ea7a0d9875db0bfeb42475f"),
                "{operation}"
            );
            assert!(operation.contains("WebDriverAgent"), "{operation}");
        }
        other => panic!("{other:?}"),
    }
    // Exit 0 with empty stdout (the mock's default) is also "not found"; misses are not
    // cached, so it is probed again.
    assert!(matches!(
        b.tap(Point { x: 0.0, y: 0.0 }).await,
        Err(Error::Unsupported { .. })
    ));
    assert_eq!(m.argvs().len(), 2);
    // A probe that cannot run (SSH down) is an error, not Unsupported.
    m.push_err(Error::Timeout(
        std::time::Duration::from_secs(1),
        "ssh".into(),
    ));
    assert!(matches!(b.ui_tree().await, Err(Error::Timeout(..))));
}

#[tokio::test]
async fn axcli_ui_tree_parses_json() {
    let (b, m) = ax_backend(crate::AxCliSetting::Auto);
    ax_found(&m);
    m.push(CommandOutput::ok(crate::axcli::tests::TREE_JSON));
    let tree = b.ui_tree().await.unwrap();
    assert_eq!(m.argvs()[2], ax(&["--json"]));
    assert_eq!(tree.count(), 5);
    assert_eq!(tree.find("Increment").unwrap().role, "Button");
    // Non-zero exit surfaces as a process error with stderr.
    m.push(CommandOutput::fail(
        1,
        "Failed to create iOS Simulator adapter: no booted device",
    ));
    match b.ui_tree().await.unwrap_err() {
        Error::Process { stderr, .. } => assert!(stderr.contains("no booted device")),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn axcli_swipe_buttons_and_type() {
    let (b, m) = ax_backend(crate::AxCliSetting::Auto);
    ax_found(&m);
    b.swipe(Swipe {
        from: Point { x: 200.0, y: 700.0 },
        to: Point { x: 200.0, y: 200.0 },
        duration: 0.4,
    })
    .await
    .unwrap();
    assert_eq!(m.argvs()[2], ax(&["--hid-swipe=200,700,200,200,400"]));

    for (name, flag) in [
        ("home", "--hid-home"),
        ("lock", "--hid-lock"),
        ("siri", "--hid-siri"),
        ("side", "--hid-side"),
    ] {
        b.press_button(name).await.unwrap();
        assert_eq!(m.argvs().last().unwrap(), &ax(&[flag]));
    }
    let n = m.argvs().len();
    match b.press_button("volume-up").await.unwrap_err() {
        Error::Unsupported { operation, .. } => {
            assert!(operation.contains("--hid-home"), "{operation}")
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(m.argvs().len(), n, "unknown buttons run nothing");

    m.push(CommandOutput::ok(
        "Set value on [4294967300] to \"hello\"\n",
    ));
    b.type_text("hello").await.unwrap();
    let call = m.calls().last().unwrap().clone();
    assert_eq!(
        call.argv,
        ax(&["--timeout", "5000", "--type", ":focused", "hello"])
    );
    assert!(call.timeout > std::time::Duration::from_secs(5));
    // Exit 0 without the success line (e.g. nothing matched) is not success.
    m.push(CommandOutput::ok("No element found for: :focused\n"));
    assert!(matches!(b.type_text("x").await, Err(Error::Process { .. })));
    m.push(CommandOutput::fail(
        1,
        "Timeout after 5003ms: No element found for: :focused",
    ));
    assert!(matches!(b.type_text("x").await, Err(Error::Process { .. })));
    let n = m.argvs().len();
    assert!(matches!(b.type_text("-x").await, Err(Error::Config(_))));
    assert_eq!(m.argvs().len(), n);
}

#[tokio::test]
async fn axcli_off_runs_nothing() {
    let (b, m) = ax_backend(crate::AxCliSetting::Off);
    assert!(b.ui_tree().await.is_err());
    assert!(b.press_button("home").await.is_err());
    assert!(m.argvs().is_empty());
    assert_eq!(b.axcli_setting(), &crate::AxCliSetting::Off);
}
