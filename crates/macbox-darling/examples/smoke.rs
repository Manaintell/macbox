//! End-to-end smoke test of [`DarlingBackend`] on a Linux host with Darling, Xvfb, xdotool and
//! ImageMagick installed.
//!
//! ```text
//! cargo run -p macbox-darling --example smoke -- <App.app | App.zip> <bundle-id> <out-dir> [tap-x tap-y]
//! ```
//!
//! Expects an app that prints "window shown" once its window is up and "button clicked" when
//! the button at (tap-x, tap-y) is clicked (see `tests/fixtures/hello_appkit.c`). Writes
//! `<out-dir>/darling-before-tap.png` and `<out-dir>/darling-after-tap.png`. Exits non-zero
//! if any step fails.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use macbox_core::{Artifact, DeviceBackend, LogQuery, Platform, Point, Swipe};
use macbox_darling::{DarlingBackend, DarlingConfig};

type R<T> = Result<T, Box<dyn std::error::Error>>;

async fn wait_for_log(b: &DarlingBackend, needle: &str, timeout: Duration) -> R<f64> {
    let t = Instant::now();
    loop {
        let lines = b
            .logs(&LogQuery {
                process: None,
                seconds: 0.0,
                limit: 10_000,
            })
            .await?;
        if lines.iter().any(|l| l.message.contains(needle)) {
            return Ok(t.elapsed().as_secs_f64());
        }
        if t.elapsed() > timeout {
            return Err(format!("'{needle}' not seen in app logs within {timeout:?}").into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Crude "is this not a blank screen" check: a uniform 1280x800 PNG compresses to ~263 bytes.
fn looks_non_blank(png: &[u8]) -> bool {
    png.len() > 1500
}

#[tokio::main]
async fn main() -> R<()> {
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()))
        .init();
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        return Err("usage: smoke <App.app|App.zip> <bundle-id> <out-dir> [tap-x tap-y]".into());
    }
    let artifact_path = PathBuf::from(&args[1]);
    let bundle_id = args[2].clone();
    let out_dir = PathBuf::from(&args[3]);
    let tap = Point {
        x: args.get(4).map(|s| s.parse()).transpose()?.unwrap_or(640.0),
        y: args.get(5).map(|s| s.parse()).transpose()?.unwrap_or(436.0),
    };
    std::fs::create_dir_all(&out_dir)?;

    let b = DarlingBackend::new(DarlingConfig::default());
    let result = run(&b, artifact_path, &bundle_id, &out_dir, tap).await;
    let t = Instant::now();
    b.shutdown().await?;
    println!("STEP shutdown ok ({:.2}s)", t.elapsed().as_secs_f64());
    result?;
    println!("SMOKE PASSED");
    Ok(())
}

async fn run(
    b: &DarlingBackend,
    artifact_path: PathBuf,
    bundle_id: &str,
    out_dir: &std::path::Path,
    tap: Point,
) -> R<()> {
    let t = Instant::now();
    b.boot().await?;
    println!(
        "STEP boot ok ({:.2}s): {:?}",
        t.elapsed().as_secs_f64(),
        b.status().await?
    );

    let t = Instant::now();
    b.install(&Artifact {
        path: artifact_path,
        platform: Platform::Macos,
        bundle_id: None,
        signed: false,
    })
    .await?;
    println!(
        "STEP install ok ({:.2}s) -> {}",
        t.elapsed().as_secs_f64(),
        b.app_root()?.display()
    );

    let t = Instant::now();
    b.launch(bundle_id).await?;
    println!(
        "STEP launch ok ({:.2}s), pid inside Darling: {:?}",
        t.elapsed().as_secs_f64(),
        b.app_pid(bundle_id).await
    );
    let shown = wait_for_log(b, "window shown", Duration::from_secs(90)).await?;
    println!("STEP window shown after {shown:.2}s");
    tokio::time::sleep(Duration::from_secs(3)).await; // let the first frame paint

    let t = Instant::now();
    let before = b.screenshot().await?;
    println!(
        "STEP screenshot ok ({:.2}s): {}x{} {} bytes",
        t.elapsed().as_secs_f64(),
        before.width,
        before.height,
        before.data.len()
    );
    std::fs::write(out_dir.join("darling-before-tap.png"), &before.data)?;
    if !looks_non_blank(&before.data) {
        return Err("screenshot looks blank (uniform image)".into());
    }

    let t = Instant::now();
    b.tap(tap).await?;
    let clicked = wait_for_log(b, "button clicked", Duration::from_secs(15)).await?;
    println!(
        "STEP tap ({}, {}) ok ({:.2}s); app logged the click after {clicked:.2}s",
        tap.x,
        tap.y,
        t.elapsed().as_secs_f64()
    );

    b.swipe(Swipe {
        from: Point { x: 100.0, y: 100.0 },
        to: Point { x: 300.0, y: 150.0 },
        duration: 0.3,
    })
    .await?;
    b.type_text("macbox").await?;
    b.press_button("escape").await?;
    let unsupported = b.press_button("home").await.is_err() && b.ui_tree().await.is_err();
    println!("STEP swipe/type/key ok; home + ui_tree unsupported as documented: {unsupported}");

    tokio::time::sleep(Duration::from_millis(500)).await;
    let after = b.screenshot().await?;
    std::fs::write(out_dir.join("darling-after-tap.png"), &after.data)?;

    let logs = b
        .logs(&LogQuery {
            process: None,
            seconds: 120.0,
            limit: 40,
        })
        .await?;
    println!("STEP logs ({} lines, last 40):", logs.len());
    for l in &logs {
        println!(
            "  [{}|{}] {}",
            l.process.as_deref().unwrap_or("-"),
            l.level.as_deref().unwrap_or("-"),
            l.message
        );
    }

    let t = Instant::now();
    b.terminate(bundle_id).await?;
    println!(
        "STEP terminate ok ({:.2}s): {:?}",
        t.elapsed().as_secs_f64(),
        b.status().await?.detail
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    let gone = b.screenshot().await?;
    std::fs::write(out_dir.join("darling-after-terminate.png"), &gone.data)?;
    println!(
        "STEP after-terminate screenshot {} bytes (blank expected: {})",
        gone.data.len(),
        !looks_non_blank(&gone.data)
    );
    if looks_non_blank(&gone.data) {
        return Err("window still visible after terminate".into());
    }
    Ok(())
}
