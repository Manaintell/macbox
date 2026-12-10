//! Before/after timings and equivalence checks of the in-process X path and the `darling shell`
//! savings, on a Linux host with Darling, Xvfb, xdotool and ImageMagick (the E2B template
//! `macbox-darling`). Build it with `--release`.
//!
//! ```text
//! perf <App.app> <bundle-id> <layout: demo|notes> <out-dir> [runs]
//! perf typing <App.app> <bundle-id> [demo|notes] [reps] [delays, e.g. x12,12,0]
//!     # lossless typing vs per-key delay (`xN` = xdotool with --delay N); the last rep of each
//!     # delay types immediately after the window appears
//! ```
//!
//! "old" = the external tools and `darling shell /bin/kill` / an always-run warm-up (a backend
//! built with [`DarlingBackend::with_runner`], no X connector, and a runner that never finds
//! host pids nor a running darlingserver); "new" = [`DarlingBackend::new`] in `InProcess` mode.
//! Both drive the same Xvfb and the same app. Prints `RESULT {json}` lines and writes PNGs to
//! `<out-dir>`.
//!
//! Layouts (content-view coordinates from the top-left of the window's content area):
//! - `demo`: `runtime/gui/demo/hello_appkit.m` (field, "Copy text" button, logs
//!   `MACBOX_EVENT button-click count=N text="..."`);
//! - `notes`: `examples/darling-notes/NotesApp.m` (field, "Add note" button, logs `ADD <text>`;
//!   the field is cleared after each add).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use macbox_core::{Artifact, DeviceBackend, LogQuery, Platform, Point, Result as MResult};
use macbox_darling::frame::decode_png_rgba;
use macbox_darling::runner::{CommandOutput, RunningProcess, SpawnSpec};
use macbox_darling::{
    argv, DarlingBackend, DarlingConfig, ProcessRunner, SystemRunner, WindowInfo, XMode,
};

type R<T> = Result<T, Box<dyn std::error::Error>>;

/// The pre-optimisation process behaviour: no host-pid shortcut, no warm-up skipping.
struct OldRunner(SystemRunner);

#[async_trait]
impl ProcessRunner for OldRunner {
    async fn run(
        &self,
        argv: &[String],
        env: &[(String, String)],
        timeout: Duration,
    ) -> MResult<CommandOutput> {
        self.0.run(argv, env, timeout).await
    }
    fn spawn(&self, spec: SpawnSpec) -> MResult<Box<dyn RunningProcess>> {
        self.0.spawn(spec)
    }
    fn spawn_detached(
        &self,
        argv: &[String],
        env: &[(String, String)],
        log: Option<&Path>,
    ) -> MResult<u32> {
        self.0.spawn_detached(argv, env, log)
    }
    fn host_pid_of_inner(&self, _inner: u32, _needle: &str) -> Option<u32> {
        None
    }
    fn darlingserver_alive(&self, _prefix: &Path) -> bool {
        false
    }
}

struct Layout {
    content_w: u32,
    content_h: u32,
    /// Click targets, content coordinates from the top-left.
    field: (u32, u32),
    button: (u32, u32),
    /// A spot that does nothing when clicked (static label).
    neutral: (u32, u32),
    title: &'static str,
}

fn layout(name: &str) -> R<Layout> {
    Ok(match name {
        // hello_appkit.m: content 560x300; field (20,200,360,26), button (400,196,140,34),
        // label (20,140,...) -- AppKit y is from the bottom.
        "demo" => Layout {
            content_w: 560,
            content_h: 300,
            field: (200, 300 - 213),
            button: (470, 300 - 213),
            neutral: (200, 300 - 108),
            title: "macbox AppKit demo",
        },
        // NotesApp.m: content 560x420; field (20,310,340,28), Add (372,308,80,32).
        "notes" => Layout {
            content_w: 560,
            content_h: 420,
            field: (190, 420 - 324),
            button: (412, 420 - 324),
            neutral: (300, 420 - 282),
            title: "macbox Notes",
        },
        other => return Err(format!("unknown layout {other}").into()),
    })
}

/// Screen point of content coordinates: the X window holds Darling's own title bar above the
/// content, so the content is the bottom `content_h` rows of the window.
fn at(w: &WindowInfo, l: &Layout, (x, y): (u32, u32)) -> Point {
    let top = w.rect.y + w.rect.height - l.content_h;
    let left = w.rect.x + (w.rect.width.saturating_sub(l.content_w)) / 2;
    Point {
        x: f64::from(left + x),
        y: f64::from(top + y),
    }
}

#[derive(Default)]
struct Stats(Vec<f64>);

impl Stats {
    fn push(&mut self, ms: f64) {
        self.0.push(ms);
    }
    fn summary(&self) -> serde_json::Value {
        let mut v = self.0.clone();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let q = |p: f64| {
            if v.is_empty() {
                return f64::NAN;
            }
            let i = ((v.len() - 1) as f64 * p).round() as usize;
            (v[i] * 100.0).round() / 100.0
        };
        serde_json::json!({"n": v.len(), "median_ms": q(0.5), "p95_ms": q(0.95), "min_ms": q(0.0), "max_ms": q(1.0)})
    }
}

fn result(op: &str, old: &Stats, new: &Stats) {
    println!(
        "RESULT {}",
        serde_json::json!({"op": op, "old": old.summary(), "new": new.summary()})
    );
}

async fn time<F, T>(f: F) -> R<(f64, T)>
where
    F: std::future::Future<Output = MResult<T>>,
{
    let t = Instant::now();
    let v = f.await?;
    Ok((t.elapsed().as_secs_f64() * 1000.0, v))
}

async fn all_logs(b: &DarlingBackend) -> Vec<String> {
    b.logs(&LogQuery {
        process: None,
        seconds: 0.0,
        limit: 100_000,
    })
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|l| l.message)
    .collect()
}

async fn wait_log(
    b: &DarlingBackend,
    needle: &str,
    skip: usize,
    timeout: Duration,
) -> Option<String> {
    let t = Instant::now();
    loop {
        if let Some(l) = all_logs(b)
            .await
            .into_iter()
            .skip(skip)
            .find(|l| l.contains(needle))
        {
            return Some(l);
        }
        if t.elapsed() > timeout {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn rgba(png: &[u8]) -> R<(u32, u32, Vec<u8>)> {
    Ok(decode_png_rgba(png)?)
}

#[tokio::main]
async fn main() -> R<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("typing") && args.len() >= 4 {
        return typing(
            PathBuf::from(&args[2]),
            &args[3],
            args.get(4).map(String::as_str).unwrap_or("demo"),
            args.get(5).map(|s| s.parse()).transpose()?.unwrap_or(2),
            args.get(6).map(String::as_str).unwrap_or("x12,12,6,2,1,0"),
        )
        .await;
    }
    if args.len() < 5 {
        return Err("usage: perf <App.app> <bundle-id> <demo|notes> <out-dir> [runs]".into());
    }
    let app = PathBuf::from(&args[1]);
    let bundle = args[2].clone();
    let lay = layout(&args[3])?;
    let out = PathBuf::from(&args[4]);
    let runs: usize = args.get(5).map(|s| s.parse()).transpose()?.unwrap_or(20);
    std::fs::create_dir_all(&out)?;

    // The "new" backend owns Xvfb; the "old" one uses the same display.
    let new = DarlingBackend::new(DarlingConfig {
        x_mode: XMode::InProcess,
        ..DarlingConfig::default()
    });
    new.boot().await?;
    let display = new.display().await.ok_or("no display")?;
    let old = DarlingBackend::with_runner(
        DarlingConfig {
            display: Some(display.clone()),
            ..DarlingConfig::default()
        },
        Arc::new(OldRunner(SystemRunner)),
    );
    old.boot().await?;
    println!("display {display}");
    new.install(&Artifact {
        path: app.clone(),
        platform: Platform::Macos,
        bundle_id: None,
        signed: false,
    })
    .await?;

    // --- darling shell round trip -------------------------------------------------------------
    let sys = SystemRunner;
    let dsh = argv::darling_warm(Path::new("darling"));
    let mut rt = Stats::default();
    for _ in 0..runs {
        let t = Instant::now();
        let o = sys.run(&dsh, &[], Duration::from_secs(60)).await?;
        rt.push(t.elapsed().as_secs_f64() * 1000.0);
        assert!(o.success());
    }
    let bin_true = sys
        .run(
            &["darling".into(), "shell".into(), "/bin/true".into()],
            &[],
            Duration::from_secs(60),
        )
        .await?;
    println!(
        "RESULT {}",
        serde_json::json!({"op": "darling_shell_sh_c_true", "stats": rt.summary(), "bin_true_exit": bin_true.code})
    );

    // --- launch the app, find its window --------------------------------------------------
    new.launch(&bundle).await?;
    let win = new
        .wait_for_window(Some(lay.title), Duration::from_secs(90))
        .await?;
    println!("window {:?}", win);
    tokio::time::sleep(Duration::from_millis(2500)).await;

    // --- screenshot equivalence: old, new, old; accept when the two old frames match -------------
    let mut identical = None;
    for attempt in 0..8 {
        let a = old.screenshot().await?;
        let n = new.screenshot().await?;
        let b = old.screenshot().await?;
        let (ra, rn, rb) = (rgba(&a.data)?, rgba(&n.data)?, rgba(&b.data)?);
        if ra != rb {
            println!("equivalence attempt {attempt}: old frames differ (caret blink?), retrying");
            continue;
        }
        let diff = ra.2.iter().zip(&rn.2).filter(|(p, q)| p != q).count();
        std::fs::write(out.join("shot-old.png"), &a.data)?;
        std::fs::write(out.join("shot-new.png"), &n.data)?;
        identical = Some((
            ra.0,
            ra.1,
            ra.2 == rn.2 && (ra.0, ra.1) == (rn.0, rn.1),
            diff,
            a.data.len(),
            n.data.len(),
        ));
        break;
    }
    println!(
        "RESULT {}",
        serde_json::json!({"op": "screenshot_equivalence", "result": identical.map(|(w, h, same, diff, lo, ln)| serde_json::json!({"width": w, "height": h, "rgba_identical": same, "differing_bytes": diff, "old_png_bytes": lo, "new_png_bytes": ln}))})
    );
    let wshot = new.screenshot_window(win.id).await?;
    std::fs::write(out.join("window.png"), &wshot.data)?;

    // --- timings, interleaved ----------------------------------------------------------------
    let (mut so, mut sn) = (Stats::default(), Stats::default());
    let (mut cap, mut enc) = (Stats::default(), Stats::default());
    for _ in 0..runs {
        so.push(time(old.screenshot()).await?.0);
        sn.push(time(new.screenshot()).await?.0);
        let (c, f) = time(new.capture_frame(None)).await?;
        cap.push(c);
        let t = Instant::now();
        let _ = f.to_png()?;
        enc.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    result("screenshot", &so, &sn);
    println!(
        "RESULT {}",
        serde_json::json!({"op": "screenshot_parts_new", "capture": cap.summary(), "png_encode": enc.summary()})
    );
    let (mut wo, mut wn) = (Stats::default(), Stats::default());
    for _ in 0..runs {
        let t = Instant::now();
        let f = new.capture_frame(Some(win.rect)).await?;
        let _ = f.to_png()?;
        wn.push(t.elapsed().as_secs_f64() * 1000.0);
        wo.push(time(new.screenshot()).await?.0);
    }
    println!(
        "RESULT {}",
        serde_json::json!({"op": "window_vs_full_screenshot_new", "window": wn.summary(), "full": wo.summary()})
    );

    let neutral = at(&win, &lay, lay.neutral);
    let (mut to, mut tn) = (Stats::default(), Stats::default());
    for _ in 0..runs {
        to.push(time(old.tap(neutral)).await?.0);
        tn.push(time(new.tap(neutral)).await?.0);
    }
    result("tap", &to, &tn);

    let (mut ko, mut kn) = (Stats::default(), Stats::default());
    for _ in 0..runs {
        ko.push(time(old.press_button("shift")).await?.0);
        kn.push(time(new.press_button("shift")).await?.0);
    }
    result("press_button(shift)", &ko, &kn);

    let (mut wo2, mut wn2) = (Stats::default(), Stats::default());
    let sw = |dur| macbox_core::Swipe {
        from: neutral,
        to: Point {
            x: neutral.x + 40.0,
            y: neutral.y,
        },
        duration: dur,
    };
    for _ in 0..runs {
        wo2.push(time(old.swipe(sw(0.0))).await?.0);
        wn2.push(time(new.swipe(sw(0.0))).await?.0);
    }
    result("swipe(0s)", &wo2, &wn2);

    // Typing into the field (state grows, irrelevant for timing); clicked first.
    new.tap(at(&win, &lay, lay.field)).await?;
    let (mut yo, mut yn) = (Stats::default(), Stats::default());
    for _ in 0..runs.min(10) {
        yo.push(time(old.type_text("hello")).await?.0);
        yn.push(time(new.type_text("hello")).await?.0);
    }
    result("type_text(5 chars)", &yo, &yn);

    // --- behaviour: repeated field -> type -> button cycles, per input path ----------------------
    let texts = [
        "Hello World 1",
        "Mixed CASE & symbols !@#$%^*()_+{}|:<>?~",
        "third cycle: abc-XYZ_123",
    ];
    let mut behaviour = serde_json::Map::new();
    let mut term = (Stats::default(), Stats::default());
    // `new` launched the app above.
    let mut owner: &DarlingBackend = &new;
    for (label, b) in [("old", &old), ("new", &new)] {
        owner.terminate(&bundle).await?;
        b.launch(&bundle).await?;
        owner = b;
        let w = new
            .wait_for_window(Some(lay.title), Duration::from_secs(90))
            .await?;
        tokio::time::sleep(Duration::from_millis(2000)).await;
        let mut got = Vec::new();
        for (i, text) in texts.iter().enumerate() {
            let skip = all_logs(b).await.len();
            b.tap(at(&w, &lay, lay.field)).await?;
            tokio::time::sleep(Duration::from_millis(300)).await;
            b.type_text(text).await?;
            tokio::time::sleep(Duration::from_millis(200)).await;
            b.tap(at(&w, &lay, lay.button)).await?;
            let needle = if args[3] == "demo" {
                "button-click"
            } else {
                "ADD "
            };
            let line = wait_log(b, needle, skip, Duration::from_secs(5)).await;
            println!("{label} cycle {i}: {line:?}");
            got.push(serde_json::json!(line));
            let s = b.screenshot().await?;
            std::fs::write(out.join(format!("{label}-cycle{i}.png")), &s.data)?;
        }
        let focus = macbox_darling::xserver::X11Server::connect(&display)?.input_focus()?;
        println!(
            "{label}: X input focus after the cycles 0x{focus:x} (app window 0x{:x}; 1 = PointerRoot)",
            w.id
        );
        behaviour.insert(label.into(), serde_json::Value::Array(got));
    }
    println!(
        "RESULT {}",
        serde_json::json!({"op": "behaviour_cycles", "texts": texts, "logs": behaviour})
    );

    // --- terminate / launch cycles --------------------------------------------------------------
    owner.terminate(&bundle).await?;
    let (mut lo, mut ln) = (Stats::default(), Stats::default());
    for _ in 0..runs.min(8) {
        for (label, b) in [("old", &old), ("new", &new)] {
            let (lms, _) = time(b.launch(&bundle)).await?;
            new.wait_for_window(Some(lay.title), Duration::from_secs(90))
                .await?;
            let (ms, _) = time(b.terminate(&bundle)).await?;
            if label == "old" {
                term.0.push(ms);
                lo.push(lms);
            } else {
                term.1.push(ms);
                ln.push(lms);
            }
        }
    }
    result("launch(until pid known)", &lo, &ln);
    result("terminate", &term.0, &term.1);

    // --- detached-session boot (CLI `boot` on an already booted session) ----------------------
    let st_old = tempfile::tempdir()?;
    let st_new = tempfile::tempdir()?;
    let dcfg = |dir: &Path| DarlingConfig {
        display: Some(display.clone()),
        state_dir: Some(dir.to_path_buf()),
        ..DarlingConfig::default()
    };
    let (mut bo, mut bn) = (Stats::default(), Stats::default());
    for _ in 0..runs {
        let o = DarlingBackend::with_runner(dcfg(st_old.path()), Arc::new(OldRunner(SystemRunner)));
        bo.push(time(o.boot()).await?.0);
        let n = DarlingBackend::new(dcfg(st_new.path()));
        bn.push(time(n.boot()).await?.0);
    }
    result("detached_boot_warm_session", &bo, &bn);

    new.shutdown().await?;
    println!("PERF DONE");
    Ok(())
}

/// Type a long mixed string into the demo's field with several per-key delays (in-process) and
/// with xdotool (`--delay 12`), and report whether the app received exactly that text.
async fn typing(app: PathBuf, bundle: &str, lay_name: &str, reps: usize, delays: &str) -> R<()> {
    const TEXT: &str = "The Quick Brown Fox jumps over the lazy dog 0123456789 !@#$%^&*()_+-=[]{};':,./<>?|`~ MiXeD CaSe end";
    let lay = layout(lay_name)?;
    let host = DarlingBackend::new(DarlingConfig {
        x_mode: XMode::InProcess,
        ..DarlingConfig::default()
    });
    host.boot().await?;
    let display = host.display().await.ok_or("no display")?;
    host.install(&Artifact {
        path: app,
        platform: Platform::Macos,
        bundle_id: None,
        signed: false,
    })
    .await?;
    let mut rows = Vec::new();
    for spec in delays.split(',') {
        let (path, mode, delay) = match spec.strip_prefix('x') {
            Some(d) => ("xdotool", XMode::Subprocess, d.parse::<u32>()?),
            None => ("xtest", XMode::InProcess, spec.parse::<u32>()?),
        };
        let (mut exact, mut total) = (0, 0);
        for rep in 0..reps {
            let immediate = rep + 1 == reps;
            let b = DarlingBackend::new(DarlingConfig {
                display: Some(display.clone()),
                type_delay_ms: delay,
                x_type_delay_ms: delay,
                x_mode: mode,
                ..DarlingConfig::default()
            });
            b.boot().await?;
            b.launch(bundle).await?;
            let w = host
                .wait_for_window(Some(lay.title), Duration::from_secs(90))
                .await?;
            if !immediate {
                tokio::time::sleep(Duration::from_millis(1500)).await;
            }
            b.tap(at(&w, &lay, lay.field)).await?;
            let (ms, _) = time(b.type_text(TEXT)).await?;
            tokio::time::sleep(Duration::from_millis(300)).await;
            b.tap(at(&w, &lay, lay.button)).await?;
            let got = if lay_name == "demo" {
                wait_log(&b, "button-click", 0, Duration::from_secs(5))
                    .await
                    .as_deref()
                    .and_then(|l| l.split_once("text=\""))
                    .map(|(_, t)| t.strip_suffix('"').unwrap_or(t).to_string())
            } else {
                wait_log(&b, "ADD ", 0, Duration::from_secs(5))
                    .await
                    .and_then(|l| l.strip_prefix("ADD ").map(String::from))
            };
            let ok = got.as_deref() == Some(TEXT);
            total += 1;
            if ok {
                exact += 1;
            } else {
                println!("typing {path} delay={delay} rep={rep} immediate={immediate}: MISMATCH got={got:?}");
            }
            println!("typing {path} delay={delay} rep={rep} immediate={immediate}: {ms:.1} ms exact={ok}");
            rows.push(serde_json::json!({"path": path, "delay_ms": delay, "rep": rep, "immediate": immediate, "ms": (ms * 10.0).round() / 10.0, "exact": ok}));
            b.terminate(bundle).await?;
        }
        println!("SUMMARY typing {lay_name} {path} delay={delay}: {exact}/{total} exact");
    }
    println!(
        "RESULT {}",
        serde_json::json!({"op": "typing_delay", "layout": lay_name, "chars": TEXT.chars().count(), "rows": rows})
    );
    host.shutdown().await?;
    Ok(())
}
