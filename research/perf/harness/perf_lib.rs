//! Library-level latency harness for the darling backend (research/perf, not shipped).
//!
//! Copy into `crates/macbox-darling/examples/perf_lib.rs` of a scratch checkout and run:
//!   cargo run --release -p macbox-darling --example perf_lib -- <App.app> <bundle-id> <exe-name> \
//!       <runs> <warmup> <mode: inproc|detached> <out.json>
//! The app must be runtime/gui/demo/hello_appkit (prints MACBOX_EVENT lines). Tap points are
//! taken from env FIELD_X/FIELD_Y (text field) and BTN_X/BTN_Y (button); defaults 280,507 / 550,507.
//! Every sample is wall time in milliseconds from a monotonic clock, in this process.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use macbox_core::{Artifact, DeviceBackend, LogQuery, Platform, Point, Swipe};
use macbox_darling::{DarlingBackend, DarlingConfig};

type R<T> = Result<T, Box<dyn std::error::Error>>;

struct Rec {
    samples: BTreeMap<String, Vec<f64>>,
    notes: BTreeMap<String, String>,
}
impl Rec {
    fn push(&mut self, k: &str, ms: f64) {
        self.samples.entry(k.to_string()).or_default().push(ms);
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn env_f(k: &str, d: f64) -> f64 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

/// Count of `MACBOX_EVENT button-click` lines and the last one.
async fn clicks(b: &DarlingBackend, exe: &str) -> (usize, String) {
    let l = b
        .logs(&LogQuery {
            process: Some(exe.to_string()),
            seconds: 0.0,
            limit: 100_000,
        })
        .await
        .unwrap_or_default();
    let c: Vec<_> = l
        .iter()
        .filter(|x| x.message.contains("button-click"))
        .collect();
    (c.len(), c.last().map(|x| x.message.clone()).unwrap_or_default())
}

async fn count_marker(b: &DarlingBackend, exe: &str, marker: &str) -> usize {
    b.logs(&LogQuery {
        process: Some(exe.to_string()),
        seconds: 0.0,
        limit: 100_000,
    })
    .await
    .unwrap_or_default()
    .iter()
    .filter(|x| x.message.contains(marker))
    .count()
}

#[tokio::main]
async fn main() -> R<()> {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 8 {
        return Err("usage: perf_lib <App.app> <bundle-id> <exe> <runs> <warmup> <inproc|detached> <out.json>".into());
    }
    let app = PathBuf::from(&a[1]);
    let bid = a[2].clone();
    let exe = a[3].clone();
    let n: usize = a[4].parse()?;
    let w: usize = a[5].parse()?;
    let detached = a[6] == "detached";
    let out = PathBuf::from(&a[7]);
    let field = Point { x: env_f("FIELD_X", 280.0), y: env_f("FIELD_Y", 507.0) };
    let btn = Point { x: env_f("BTN_X", 550.0), y: env_f("BTN_Y", 507.0) };
    let blank = Point { x: env_f("BLANK_X", 1100.0), y: env_f("BLANK_Y", 100.0) };

    let mut cfg = DarlingConfig::default();
    if detached {
        let d = std::env::temp_dir().join(format!("perf-lib-state-{}", std::process::id()));
        cfg.state_dir = Some(d);
    }
    let b = DarlingBackend::new(cfg);
    let mut r = Rec { samples: BTreeMap::new(), notes: BTreeMap::new() };
    r.notes.insert("mode".into(), a[6].clone());
    r.notes.insert("runs".into(), n.to_string());
    r.notes.insert("warmup".into(), w.to_string());
    let art = Artifact { path: app.clone(), platform: Platform::Macos, bundle_id: None, signed: false };

    // boot / shutdown (container up, Xvfb cycled)
    for i in 0..(w + n) {
        let t = Instant::now();
        b.boot().await?;
        let bt = ms(t);
        let t = Instant::now();
        b.shutdown().await?;
        let st = ms(t);
        if i >= w {
            r.push("boot_xvfb_cycle", bt);
            r.push("shutdown", st);
        }
    }
    b.boot().await?;
    for i in 0..(w + n) {
        let t = Instant::now();
        b.boot().await?;
        if i >= w {
            r.push("boot_already_booted", ms(t));
        }
    }
    for i in 0..(w + n) {
        let t = Instant::now();
        b.status().await?;
        if i >= w {
            r.push("status", ms(t));
        }
    }
    for i in 0..(w + n) {
        let t = Instant::now();
        b.install(&art).await?;
        if i >= w {
            r.push("install", ms(t));
        }
    }
    // launch: return of launch(), then time to window-shown marker (10 ms poll), terminate
    for i in 0..(w + n) {
        // detached mode truncates the per-app log at every launch; in-process keeps one buffer
        let before = if detached { 0 } else { count_marker(&b, &exe, "window-shown").await };
        let t = Instant::now();
        b.launch(&bid).await?;
        let l = ms(t);
        let mut shown = None;
        let dl = Instant::now() + Duration::from_secs(60);
        while Instant::now() < dl {
            if count_marker(&b, &exe, "window-shown").await > before {
                shown = Some(ms(t));
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // let it paint before terminating
        tokio::time::sleep(Duration::from_millis(300)).await;
        let t2 = Instant::now();
        b.terminate(&bid).await?;
        let tt = ms(t2);
        if i >= w {
            r.push("launch_return", l);
            if let Some(s) = shown {
                r.push("launch_to_window_shown_log", s);
            }
            r.push("terminate", tt);
        }
    }
    // final launch for the interaction tests
    b.launch(&bid).await?;
    let dl = Instant::now() + Duration::from_secs(60);
    while count_marker(&b, &exe, "window-shown").await == 0 && Instant::now() < dl {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let mut sizes = vec![];
    for i in 0..(w + n) {
        let t = Instant::now();
        let s = b.screenshot().await?;
        if i >= w {
            r.push("screenshot", ms(t));
            sizes.push(s.data.len() as f64);
        }
    }
    r.samples.insert("screenshot_bytes".into(), sizes);

    for i in 0..(w + n) {
        let t = Instant::now();
        b.tap(blank).await?;
        if i >= w {
            r.push("tap_blank", ms(t));
        }
    }
    // tap the button: time to tap() return and to the app's click log line (5 ms poll)
    let (c0, _) = clicks(&b, &exe).await;
    let mut seen = c0;
    let mut missed = 0;
    for i in 0..(w + n) {
        let t = Instant::now();
        b.tap(btn).await?;
        let tr = ms(t);
        let dl = Instant::now() + Duration::from_secs(10);
        let mut got = None;
        while Instant::now() < dl {
            let (c, _) = clicks(&b, &exe).await;
            if c > seen {
                seen = c;
                got = Some(ms(t));
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if got.is_none() {
            missed += 1;
        }
        if i >= w {
            r.push("tap_button_return", tr);
            if let Some(g) = got {
                r.push("tap_to_app_event", g);
            }
        }
    }
    r.notes.insert("tap_button_missed_events".into(), missed.to_string());

    for i in 0..(w + n) {
        let t = Instant::now();
        b.swipe(Swipe { from: Point { x: 900.0, y: 100.0 }, to: Point { x: 1000.0, y: 150.0 }, duration: 0.1 }).await?;
        if i >= w {
            r.push("swipe_0.1s", ms(t));
        }
    }
    for i in 0..(w + n) {
        let t = Instant::now();
        b.press_button("escape").await?;
        if i >= w {
            r.push("press_key", ms(t));
        }
    }
    // type: focus the field first, then type strings of several lengths and clear them
    b.tap(field).await?;
    for len in [1usize, 10, 50] {
        let s: String = "abcdefghij".chars().cycle().take(len).collect();
        for i in 0..(w + n) {
            b.press_button("ctrl+a").await.ok();
            b.press_button("backspace").await.ok();
            let t = Instant::now();
            b.type_text(&s).await?;
            if i >= w {
                r.push(&format!("type_{len}"), ms(t));
            }
        }
    }
    // verify typed text reaches the app: type a sentinel and press the button
    b.press_button("ctrl+a").await.ok();
    b.press_button("backspace").await.ok();
    b.type_text("perfcheck").await?;
    b.tap(btn).await?;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let (_, last) = clicks(&b, &exe).await;
    r.notes.insert("type_verify_last_click".into(), last);

    for i in 0..(w + n) {
        let t = Instant::now();
        let _ = b.logs(&LogQuery { process: None, seconds: 60.0, limit: 200 }).await?;
        if i >= w {
            r.push("logs", ms(t));
        }
    }
    // agent loop: screenshot -> tap -> screenshot -> type -> screenshot
    for i in 0..(w + n) {
        let t = Instant::now();
        let mut parts = vec![];
        let p = Instant::now();
        b.screenshot().await?;
        parts.push(ms(p));
        let p = Instant::now();
        b.tap(field).await?;
        parts.push(ms(p));
        let p = Instant::now();
        b.screenshot().await?;
        parts.push(ms(p));
        let p = Instant::now();
        b.type_text("hello").await?;
        parts.push(ms(p));
        let p = Instant::now();
        b.screenshot().await?;
        parts.push(ms(p));
        if i >= w {
            r.push("agent_loop_5step", ms(t));
            for (k, v) in ["loop_shot1", "loop_tap", "loop_shot2", "loop_type5", "loop_shot3"].iter().zip(parts) {
                r.push(k, v);
            }
        }
    }
    b.terminate(&bid).await.ok();
    b.shutdown().await?;

    let mut j = serde_json::Map::new();
    j.insert("notes".into(), serde_json::to_value(&r.notes)?);
    j.insert("samples_ms".into(), serde_json::to_value(&r.samples)?);
    std::fs::write(&out, serde_json::to_vec_pretty(&j)?)?;
    println!("wrote {}", out.display());
    Ok(())
}
