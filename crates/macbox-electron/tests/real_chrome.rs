//! Opt-in check of the CDP layer against a real Chromium build:
//!
//! ```sh
//! MACBOX_CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
//!   cargo test -p macbox-electron --test real_chrome -- --ignored --nocapture
//! ```
//!
//! This exercises exactly the launch path ElectronBackend uses for Electron
//! (`--remote-debugging-port=0 --user-data-dir=<tmp>`, DevToolsActivePort, /json/list, CDP),
//! with Chrome in headless mode standing in for an Electron window.

use std::time::Duration;

use macbox_core::{Artifact, DeviceBackend, ImageFormat, LogQuery, Platform, Point};
use macbox_electron::{DisplayMode, ElectronBackend, ElectronBackendConfig};
use serde_json::json;

const PAGE: &str = "data:text/html,<title>Probe</title><button id=b style='position:absolute;left:40px;top:50px;width:120px;height:40px' onclick=\"console.log('clicked',1+1)\">Login</button><input id=i aria-label=Name style='position:absolute;left:40px;top:120px;width:200px;height:30px'>";

#[tokio::test]
#[ignore = "needs a real Chromium: set MACBOX_CHROME"]
async fn real_chrome_cdp_round_trip() {
    let Ok(chrome) = std::env::var("MACBOX_CHROME") else {
        eprintln!("MACBOX_CHROME not set; skipping");
        return;
    };
    let b = ElectronBackend::new(ElectronBackendConfig {
        display: DisplayMode::None,
        no_sandbox: Some(false),
        extra_args: vec![
            "--headless=new".into(),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-gpu".into(),
            "--window-size=800,600".into(),
            PAGE.into(),
        ],
        launch_timeout: Duration::from_secs(30),
        ..Default::default()
    });
    b.install(&Artifact {
        path: chrome.into(),
        platform: Platform::Linux,
        bundle_id: None,
        signed: false,
    })
    .await
    .unwrap();
    b.launch("probe").await.unwrap();
    println!("status: {:?}", b.status().await.unwrap());

    // Wait for the page to load.
    for _ in 0..50 {
        let r = b
            .cdp_call(
                "Runtime.evaluate",
                json!({"expression":"document.readyState","returnByValue":true}),
            )
            .await
            .unwrap();
        if r["result"]["value"] == "complete" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let shot = b.screenshot().await.unwrap();
    println!(
        "screenshot {:?} {}x{} ({} bytes)",
        shot.format,
        shot.width,
        shot.height,
        shot.data.len()
    );
    assert_eq!(shot.format, ImageFormat::Png);
    assert!(shot.width > 0 && shot.height > 0);

    let tree = b.ui_tree().await.unwrap();
    println!("ui tree: {} nodes, root role {}", tree.count(), tree.role);
    let login = tree.find("Login").expect("Login button in AX tree").clone();
    println!("Login: role={} frame={:?}", login.role, login.frame);
    assert_eq!(login.role, "button");
    assert!(
        (login.frame.x - 40.0).abs() < 1.0 && (login.frame.y - 50.0).abs() < 1.0,
        "{:?}",
        login.frame
    );
    assert!((login.frame.width - 120.0).abs() < 1.0, "{:?}", login.frame);

    b.tap(login.frame.center()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let logs = b
        .logs(&LogQuery {
            process: Some("renderer".into()),
            seconds: 60.0,
            limit: 50,
        })
        .await
        .unwrap();
    println!("renderer logs: {logs:?}");
    assert!(logs.iter().any(|l| l.message == "clicked 2"), "{logs:?}");

    let input = tree.find("Name").expect("input in AX tree").clone();
    b.tap(input.frame.center()).await.unwrap();
    b.type_text("héllo").await.unwrap();
    let v = b
        .cdp_call(
            "Runtime.evaluate",
            json!({"expression":"document.getElementById('i').value","returnByValue":true}),
        )
        .await
        .unwrap();
    assert_eq!(v["result"]["value"], "héllo");

    b.swipe(macbox_core::Swipe {
        from: Point { x: 10.0, y: 10.0 },
        to: Point { x: 300.0, y: 300.0 },
        duration: 0.2,
    })
    .await
    .unwrap();
    let main = b
        .logs(&LogQuery {
            process: Some("main".into()),
            seconds: 60.0,
            limit: 20,
        })
        .await
        .unwrap();
    println!("main-process lines: {main:?}");
    b.shutdown().await.unwrap();
}
