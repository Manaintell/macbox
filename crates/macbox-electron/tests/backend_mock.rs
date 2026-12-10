//! ElectronBackend end to end against a fake app (shell script) and the mock CDP server.

mod common;

use std::time::Duration;

use macbox_core::{
    Artifact, DeviceBackend, Error, ImageFormat, LogQuery, Platform, Point, Rect, Swipe,
};
use macbox_electron::{DisplayMode, ElectronBackend, ElectronBackendConfig, SwipeMode};

fn linux_artifact(path: std::path::PathBuf) -> Artifact {
    Artifact {
        path,
        platform: Platform::Linux,
        bundle_id: None,
        signed: false,
    }
}

fn cfg() -> ElectronBackendConfig {
    ElectronBackendConfig {
        display: DisplayMode::Existing(":42".into()),
        no_sandbox: Some(false),
        launch_timeout: Duration::from_secs(10),
        request_timeout: Duration::from_secs(5),
        kill_grace: Duration::from_secs(2),
        ..Default::default()
    }
}

fn all_logs() -> LogQuery {
    LogQuery {
        process: None,
        seconds: 60.0,
        limit: 1000,
    }
}

#[tokio::test]
async fn launch_drive_observe_terminate() {
    let m = common::start().await;
    let dir = tempfile::tempdir().unwrap();
    let app = common::fake_app(dir.path(), m.port);
    let b = ElectronBackend::new(cfg());
    b.boot().await.unwrap();
    b.install(&linux_artifact(app)).await.unwrap();
    b.launch("ignored").await.unwrap();
    assert_eq!(b.devtools_port().await, Some(m.port));
    let st = b.status().await.unwrap();
    assert!(st.ready, "{}", st.detail);
    assert!(
        st.detail.contains("Mock App") && st.detail.contains(":42"),
        "{}",
        st.detail
    );

    // Screenshot: Page.captureScreenshot(png) decoded.
    let s = b.screenshot().await.unwrap();
    assert_eq!((s.format, s.width, s.height), (ImageFormat::Png, 1280, 800));
    assert_eq!(m.calls_of("Page.captureScreenshot")[0]["format"], "png");

    // Tap: move, press (left, buttons 1, clickCount 1), release, in CSS px.
    b.tap(Point { x: 140.0, y: 215.0 }).await.unwrap();
    let mouse = m.calls_of("Input.dispatchMouseEvent");
    let kinds: Vec<&str> = mouse.iter().map(|p| p["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["mouseMoved", "mousePressed", "mouseReleased"]);
    assert_eq!(mouse[1]["button"], "left");
    assert_eq!(mouse[1]["buttons"], 1);
    assert_eq!(mouse[1]["clickCount"], 1);
    assert_eq!(
        (mouse[1]["x"].as_f64(), mouse[1]["y"].as_f64()),
        (Some(140.0), Some(215.0))
    );
    assert_eq!(mouse[2]["buttons"], 0);

    // Swipe (default SwipeMode::Scroll): pointer to `from`, then mouseWheel events at `from`
    // whose deltas add up to from - to (finger down => content scrolls up => negative deltaY).
    b.swipe(Swipe {
        from: Point { x: 10.0, y: 10.0 },
        to: Point { x: 10.0, y: 110.0 },
        duration: 0.1,
    })
    .await
    .unwrap();
    let mouse = m.calls_of("Input.dispatchMouseEvent");
    let sw = &mouse[3..];
    assert_eq!(sw[0]["type"], "mouseMoved");
    let wheels = &sw[1..];
    assert!(wheels.len() >= 5, "{wheels:?}");
    assert!(wheels.iter().all(|p| p["type"] == "mouseWheel"
        && p["x"].as_f64() == Some(10.0)
        && p["y"].as_f64() == Some(10.0)));
    let total = |k: &str| wheels.iter().map(|p| p[k].as_f64().unwrap()).sum::<f64>();
    assert!(
        (total("deltaY") + 100.0).abs() < 1e-6,
        "{}",
        total("deltaY")
    );
    assert!(total("deltaX").abs() < 1e-6);
    assert!(
        !sw.iter().any(|p| p["type"] == "mousePressed"),
        "a scroll must not press a button"
    );

    // Typing.
    b.type_text("héllo").await.unwrap();
    assert_eq!(m.calls_of("Input.insertText")[0]["text"], "héllo");

    // UI tree: AX nodes mapped, ignored node hoisted, frame from DOM.getBoxModel.
    let tree = b.ui_tree().await.unwrap();
    assert_eq!(tree.role, "RootWebArea");
    let login = tree.find("Login").unwrap();
    assert_eq!(login.role, "button");
    assert_eq!(
        login.frame,
        Rect {
            x: 100.0,
            y: 200.0,
            width: 80.0,
            height: 30.0
        }
    );
    assert_eq!(
        tree.find("abc").unwrap().frame,
        Rect::default(),
        "box model error leaves zero frame"
    );
    let ids: Vec<i64> = m
        .calls_of("DOM.getBoxModel")
        .iter()
        .map(|p| p["backendNodeId"].as_i64().unwrap())
        .collect();
    assert_eq!(ids.len(), 3);

    // Logs: main-process stdout/stderr and renderer console/Log events.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let logs = b.logs(&all_logs()).await.unwrap();
    let msgs: Vec<&str> = logs.iter().map(|l| l.message.as_str()).collect();
    assert!(msgs.contains(&"display=:42"), "{msgs:?}");
    assert!(
        msgs.iter()
            .any(|m| m.starts_with("args: --remote-debugging-port=0 --user-data-dir=")),
        "{msgs:?}"
    );
    assert!(msgs.contains(&"main warns"), "{msgs:?}");
    assert!(msgs.contains(&"hello from renderer 7"), "{msgs:?}");
    assert!(msgs.contains(&"renderer oops"), "{msgs:?}");
    let renderer = b
        .logs(&LogQuery {
            process: Some("renderer".into()),
            seconds: 60.0,
            limit: 1,
        })
        .await
        .unwrap();
    assert_eq!(renderer.len(), 1);
    assert_eq!(renderer[0].level.as_deref(), Some("error"));
    assert!(m
        .methods()
        .starts_with(&["Runtime.enable".to_string(), "Log.enable".to_string()]));

    // Unsupported.
    assert!(matches!(
        b.press_button("home").await,
        Err(Error::Unsupported { .. })
    ));

    // Relaunch replaces the running app; terminate and shutdown are idempotent.
    b.launch("ignored").await.unwrap();
    assert_eq!(
        m.ws_connections.load(std::sync::atomic::Ordering::SeqCst),
        2
    );
    b.terminate("ignored").await.unwrap();
    assert_eq!(b.devtools_port().await, None);
    assert!(matches!(b.screenshot().await, Err(Error::NotFound(_))));
    b.terminate("ignored").await.unwrap();
    b.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn app_that_exits_reports_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let app = common::write_exec(
        &dir.path().join("crashy"),
        "#!/bin/sh\necho 'Missing X server or $DISPLAY' >&2\nexit 3\n",
    );
    let b = ElectronBackend::new(cfg());
    b.install(&linux_artifact(app)).await.unwrap();
    match b.launch("x").await {
        Err(Error::Process { code, stderr, .. }) => {
            assert_eq!(code, Some(3));
            assert!(stderr.contains("Missing X server"), "{stderr}");
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(b.devtools_port().await, None);
}

#[tokio::test]
async fn app_without_devtools_times_out() {
    let dir = tempfile::tempdir().unwrap();
    let app = common::write_exec(&dir.path().join("silent"), "#!/bin/sh\nexec sleep 30\n");
    let b = ElectronBackend::new(ElectronBackendConfig {
        launch_timeout: Duration::from_millis(400),
        ..cfg()
    });
    b.install(&linux_artifact(app)).await.unwrap();
    let t0 = std::time::Instant::now();
    let r = b.launch("x").await;
    assert!(matches!(r, Err(Error::Timeout(..))), "{r:?}");
    assert!(t0.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn announced_endpoint_on_stderr_is_used() {
    // An app that only prints Chromium's "DevTools listening on" line (no DevToolsActivePort).
    let m = common::start().await;
    let dir = tempfile::tempdir().unwrap();
    let app = common::write_exec(
        &dir.path().join("announcer"),
        &format!("#!/bin/sh\necho 'DevTools listening on ws://127.0.0.1:{}/devtools/browser/abc' >&2\nexec sleep 30\n", m.port),
    );
    let b = ElectronBackend::new(cfg());
    b.install(&linux_artifact(app)).await.unwrap();
    b.launch("x").await.unwrap();
    assert_eq!(b.devtools_port().await, Some(m.port));
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn spawns_xvfb_on_a_free_display_and_kills_it() {
    let m = common::start().await;
    let x = tempfile::tempdir().unwrap();
    let sock_dir = x.path().join("x11-unix");
    std::fs::create_dir_all(&sock_dir).unwrap();
    // :99 is taken (lock file); the fake Xvfb fails on :100; :101 works.
    std::fs::write(x.path().join(".X99-lock"), "").unwrap();
    let xvfb = common::write_exec(
        &x.path().join("Xvfb"),
        &format!(
            "#!/bin/sh\nn=\"${{1#:}}\"\n[ \"$n\" = 100 ] && exit 1\n\
             [ \"$2 $3 $4 $5 $6\" = '-screen 0 1280x800x24 -nolisten tcp' ] || exit 9\n\
             touch '{}'/X$n\nexec sleep 30\n",
            sock_dir.display()
        ),
    );
    let b = ElectronBackend::new(ElectronBackendConfig {
        display: DisplayMode::Xvfb,
        xvfb_program: xvfb,
        x11_socket_dir: sock_dir.clone(),
        x11_lock_dir: x.path().to_path_buf(),
        xvfb_start_timeout: Duration::from_secs(5),
        ..cfg()
    });
    b.boot().await.unwrap();
    assert_eq!(b.display().await.as_deref(), Some(":101"));
    assert!(b
        .status()
        .await
        .unwrap()
        .detail
        .contains(":101 (Xvfb, ours)"));
    b.boot().await.unwrap(); // idempotent
    let app = common::fake_app(x.path(), m.port);
    b.install(&linux_artifact(app)).await.unwrap();
    b.launch("x").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let logs = b
        .logs(&LogQuery {
            process: Some("main".into()),
            seconds: 60.0,
            limit: 100,
        })
        .await
        .unwrap();
    assert!(logs.iter().any(|l| l.message == "display=:101"), "{logs:?}");
    b.shutdown().await.unwrap();
    assert_eq!(b.display().await, None);
    assert!(!b.status().await.unwrap().ready);
}

#[tokio::test]
async fn missing_xvfb_is_tool_missing() {
    let b = ElectronBackend::new(ElectronBackendConfig {
        display: DisplayMode::Xvfb,
        xvfb_program: "definitely-not-xvfb-xyz".into(),
        ..cfg()
    });
    assert!(matches!(b.boot().await, Err(Error::ToolMissing { .. })));
}

#[tokio::test]
async fn swipe_drag_mode_presses_moves_and_releases() {
    let m = common::start().await;
    let dir = tempfile::tempdir().unwrap();
    let app = common::fake_app(dir.path(), m.port);
    let b = ElectronBackend::new(ElectronBackendConfig {
        swipe_mode: SwipeMode::Drag,
        ..cfg()
    });
    b.install(&linux_artifact(app)).await.unwrap();
    b.launch("x").await.unwrap();
    b.swipe(Swipe {
        from: Point { x: 10.0, y: 10.0 },
        to: Point { x: 10.0, y: 110.0 },
        duration: 0.1,
    })
    .await
    .unwrap();
    let sw = m.calls_of("Input.dispatchMouseEvent");
    assert_eq!(sw[0]["type"], "mouseMoved");
    assert_eq!(sw[1]["type"], "mousePressed");
    let last = sw.last().unwrap();
    assert_eq!(last["type"], "mouseReleased");
    assert_eq!(last["y"].as_f64(), Some(110.0));
    let moves = &sw[2..sw.len() - 1];
    assert!(moves.len() >= 5);
    assert!(moves
        .iter()
        .all(|p| p["type"] == "mouseMoved" && p["buttons"] == 1));
    assert!(!sw.iter().any(|p| p["type"] == "mouseWheel"));
    b.shutdown().await.unwrap();
}

/// An "app" that dies the way Chromium does when its sandbox cannot be set up.
fn sandbox_crash_app(dir: &std::path::Path) -> std::path::PathBuf {
    common::write_exec(
        &dir.join("sandbox-crash"),
        "#!/bin/sh\n\
         echo \"[1:1:FATAL:setuid_sandbox_host.cc(158)] The SUID sandbox helper binary was found, \
         but is not configured correctly. Rather than run without sandboxing I'm aborting now.\" >&2\n\
         exit 133\n",
    )
}

#[tokio::test]
async fn sandbox_abort_names_the_no_sandbox_option() {
    let dir = tempfile::tempdir().unwrap();
    let app = sandbox_crash_app(dir.path());
    // Sandbox kept on (as an operator might configure): the failure says how to fix it.
    let b = ElectronBackend::new(cfg());
    b.install(&linux_artifact(app.clone())).await.unwrap();
    match b.launch("x").await {
        Err(Error::Config(m)) => {
            assert!(m.contains("no_sandbox"), "{m}");
            assert!(m.contains("SUID sandbox helper"), "{m}");
        }
        other => panic!("expected a Config error, got {other:?}"),
    }
    // With --no-sandbox already passed, the same exit is a plain process failure.
    let b = ElectronBackend::new(ElectronBackendConfig {
        no_sandbox: Some(true),
        ..cfg()
    });
    b.install(&linux_artifact(app)).await.unwrap();
    assert!(matches!(b.launch("x").await, Err(Error::Process { .. })));
}

#[test]
fn no_sandbox_defaults() {
    use macbox_electron::resolve_no_sandbox;
    // Linux: on by default (Playwright's default), root or not.
    assert!(resolve_no_sandbox(None, true, false));
    assert!(resolve_no_sandbox(None, true, true));
    // Elsewhere only as root.
    assert!(!resolve_no_sandbox(None, false, false));
    assert!(resolve_no_sandbox(None, false, true));
    // An explicit setting always wins.
    assert!(!resolve_no_sandbox(Some(false), true, true));
    assert!(resolve_no_sandbox(Some(true), false, false));
}
