//! The hyperfine-style measurement loop.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use macbox_core::{Artifact, DeviceBackend, Error, MacboxConfig, Platform, Screenshot};
use tokio::time::{timeout, Instant};

use crate::env::EnvInfo;
use crate::report::{
    now_rfc3339, BenchReport, Phase, RunError, Sample, ScenarioReport, ScenarioStatus,
    SCHEMA_VERSION,
};
use crate::stats::Stats;
use crate::{BenchConfig, Scenario};

/// A scenario is abandoned after this many consecutive failed iterations.
pub const MAX_CONSECUTIVE_FAILURES: u32 = 3;

/// Budget for the screen to change after a tap ([`Scenario::TapToPixelChange`]).
pub const TAP_CHANGE_TIMEOUT: Duration = Duration::from_secs(10);

/// Budget for the screen to settle (two identical consecutive screenshots) before a tap.
pub const SETTLE_BUDGET: Duration = Duration::from_secs(5);

/// Per-call screenshot timeout inside polling loops (vphoned clients use 60 s).
pub(crate) const SCREENSHOT_CALL_TIMEOUT: Duration = Duration::from_secs(60);

/// Timeouts for prepare steps.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(600);
const SMALL_PREP_TIMEOUT: Duration = Duration::from_secs(60);
const FS_PREP_TIMEOUT: Duration = Duration::from_secs(600);

/// Hard cap on polling iterations, so a backend that returns instantly can never spin forever.
const MAX_POLLS: u32 = 1_000_000;

/// Build-output directories removed before a clean build: SwiftPM's default scratch path and
/// xtool's artifact dir (docs/research/bench-methods.md:104,139; xtool.md:35,39).
const CLEAN_DIRS: [&str; 2] = [".build", "xtool"];

/// Run every scenario in `cfg` against `backend` and return the report. Never panics and
/// never returns early: failures are recorded per scenario.
///
/// Builds ([`Scenario::Build`]) use `MacboxConfig::default()` with `apply_env()` (so
/// `OSXCROSS_ROOT` is honoured); use [`run_with_macbox_config`] to pass a loaded config.
pub async fn run(backend: Arc<dyn DeviceBackend>, cfg: &BenchConfig, env: &EnvInfo) -> BenchReport {
    let mut mc = MacboxConfig::default();
    mc.apply_env();
    run_with_macbox_config(backend, cfg, env, &mc).await
}

/// [`run`] with an explicit [`MacboxConfig`] for the build scenario.
pub async fn run_with_macbox_config(
    backend: Arc<dyn DeviceBackend>,
    cfg: &BenchConfig,
    env: &EnvInfo,
    macbox_cfg: &MacboxConfig,
) -> BenchReport {
    let started_at = now_rfc3339();
    let t0 = Instant::now();
    tracing::info!(
        backend = backend.name(),
        warmup = cfg.warmup,
        runs = cfg.runs,
        scenarios = cfg.scenarios.len(),
        "bench start"
    );
    let ctx = Ctx {
        backend: backend.as_ref(),
        cfg,
        mc: macbox_cfg,
    };
    let mut scenarios = Vec::with_capacity(cfg.scenarios.len());
    for sc in &cfg.scenarios {
        scenarios.push(run_scenario(&ctx, *sc).await);
    }
    let report = BenchReport {
        schema_version: SCHEMA_VERSION,
        started_at,
        finished_at: now_rfc3339(),
        total_ms: ns_to_ms(elapsed_ns(t0)),
        env: env.clone(),
        config: cfg.clone(),
        scenarios,
    };
    tracing::info!(total_ms = report.total_ms, "bench done");
    report
}

struct Ctx<'a> {
    backend: &'a dyn DeviceBackend,
    cfg: &'a BenchConfig,
    mc: &'a MacboxConfig,
}

/// Inputs resolved once per scenario (untimed).
enum Setup {
    None,
    Install(Artifact),
    Launch(String),
    Tap(macbox_core::Point),
    Build(std::path::PathBuf),
}

/// What one measured operation produced.
struct Measured {
    ns: u64,
    value: f64,
    detail: BTreeMap<String, f64>,
    /// Largest single poll duration (ms), for polling scenarios.
    resolution_ms: Option<f64>,
}

impl Measured {
    fn timed(ns: u64) -> Measured {
        Measured {
            ns,
            value: ns_to_ms(ns),
            detail: BTreeMap::new(),
            resolution_ms: None,
        }
    }
    fn with(mut self, k: &str, v: f64) -> Measured {
        if v.is_finite() {
            self.detail.insert(k.to_string(), v);
        }
        self
    }
}

fn elapsed_ns(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

fn ns_to_ms(ns: u64) -> f64 {
    ns as f64 / 1e6
}

/// Errors that mean "this scenario cannot run here" rather than "this run failed".
fn skip_reason(e: &Error) -> Option<String> {
    match e {
        Error::Unsupported { .. } | Error::ToolMissing { .. } => Some(e.to_string()),
        _ => None,
    }
}

async fn with_timeout<T, F>(d: Duration, what: &str, f: F) -> Result<T, Error>
where
    F: std::future::Future<Output = Result<T, Error>>,
{
    match timeout(d, f).await {
        Ok(r) => r,
        Err(_) => Err(Error::Timeout(d, what.to_string())),
    }
}

fn skipped(base: ScenarioReport, reason: impl Into<String>) -> ScenarioReport {
    let reason = reason.into();
    tracing::info!(scenario = %base.name, %reason, "scenario skipped");
    ScenarioReport {
        status: ScenarioStatus::Skipped { reason },
        samples: Vec::new(),
        stats: None,
        ..base
    }
}

fn push_warning(r: &mut ScenarioReport, w: String) {
    if !r.warnings.contains(&w) {
        r.warnings.push(w);
    }
}

async fn resolve_setup(ctx: &Ctx<'_>, sc: Scenario) -> Result<Setup, String> {
    let cfg = ctx.cfg;
    match sc {
        Scenario::Install => {
            let path = cfg
                .artifact
                .clone()
                .ok_or("no artifact configured (BenchConfig.artifact / --artifact)")?;
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let platform = if ext == "ipa" {
                Platform::Ios
            } else {
                match with_timeout(
                    SMALL_PREP_TIMEOUT,
                    "status() for install platform",
                    ctx.backend.status(),
                )
                .await
                {
                    Ok(st) => st.platform,
                    Err(e) => {
                        tracing::debug!(error = %e, "status() failed; assuming ios artifact");
                        Platform::Ios
                    }
                }
            };
            Ok(Setup::Install(Artifact {
                path,
                platform,
                bundle_id: cfg.bundle_id.clone(),
                signed: false,
            }))
        }
        Scenario::Launch => {
            cfg.bundle_id.clone().map(Setup::Launch).ok_or_else(|| {
                "no bundle id configured (BenchConfig.bundle_id / --bundle-id)".into()
            })
        }
        Scenario::TapToPixelChange => {
            let p = cfg
                .tap_point
                .ok_or("no tap point configured (BenchConfig.tap_point / --tap X,Y)")?;
            if !(p.x.is_finite() && p.y.is_finite()) || p.x < 0.0 || p.y < 0.0 {
                return Err(format!("invalid tap point ({}, {})", p.x, p.y));
            }
            Ok(Setup::Tap(p))
        }
        Scenario::ScreenshotFps { seconds: 0 } => Err("screenshot_fps window must be ≥ 1 s".into()),
        Scenario::Build { clean } => {
            let dir = cfg
                .project_dir
                .clone()
                .ok_or("no project dir configured (BenchConfig.project_dir / --project)")?;
            if clean {
                match macbox_build::detect(&dir) {
                    Ok(macbox_build::ProjectKind::CargoMacos) => {
                        return Err("clean build of a Cargo project is unsupported: the cargo target dir \
                                    (CARGO_TARGET_DIR / workspace root) is not determined, so nothing is deleted"
                            .into())
                    }
                    Ok(macbox_build::ProjectKind::Electron) => {
                        return Err("clean build of an Electron project is unsupported: electron-builder writes to \
                                    dist/ (or its configured output) and caches Electron downloads outside the project, \
                                    so removing .build/ and xtool/ would not make it clean"
                            .into())
                    }
                    Ok(_) => {}
                    Err(e) => return Err(format!("cannot detect project kind: {e}")),
                }
            }
            Ok(Setup::Build(dir))
        }
        _ => Ok(Setup::None),
    }
}

async fn run_scenario(ctx: &Ctx<'_>, sc: Scenario) -> ScenarioReport {
    let cfg = ctx.cfg;
    let mut rep = ScenarioReport {
        scenario: sc,
        name: sc.name(),
        unit: sc.unit(),
        status: ScenarioStatus::Ok,
        warmup: cfg.warmup,
        runs_requested: cfg.runs,
        samples: Vec::new(),
        stats: None,
        resolution_ms: None,
        errors: Vec::new(),
        warnings: Vec::new(),
    };
    tracing::info!(scenario = %rep.name, "scenario start");
    if cfg.runs == 0 {
        return skipped(rep, "runs = 0");
    }
    let setup = match resolve_setup(ctx, sc).await {
        Ok(s) => s,
        Err(reason) => return skipped(rep, reason),
    };

    let total = cfg.warmup.saturating_add(cfg.runs);
    let mut consecutive = 0u32;
    let mut last_error: Option<String> = None;
    for i in 0..total {
        let is_warmup = i < cfg.warmup;

        // Prepare (untimed).
        match prepare(ctx, sc, &setup, &mut rep).await {
            Ok(()) => {}
            Err(e) => {
                if let Some(reason) = skip_reason(&e) {
                    return skipped(rep, format!("prepare step unsupported: {reason}"));
                }
                tracing::warn!(scenario = %rep.name, iteration = i, error = %e, "prepare failed");
                last_error = Some(e.to_string());
                rep.errors.push(RunError {
                    phase: Phase::Prepare,
                    iteration: i,
                    error: e.to_string(),
                });
                consecutive += 1;
                if consecutive >= MAX_CONSECUTIVE_FAILURES {
                    push_warning(
                        &mut rep,
                        format!("abandoned after {consecutive} consecutive failures"),
                    );
                    break;
                }
                continue;
            }
        }

        // Measure.
        let res = with_timeout(
            sc.timeout(),
            &format!("{} run", sc.name()),
            measure(ctx, sc, &setup, &mut rep),
        )
        .await;
        match res {
            Ok(m) => {
                consecutive = 0;
                if let Some(r) = m.resolution_ms {
                    rep.resolution_ms = Some(rep.resolution_ms.map_or(r, |x: f64| x.max(r)));
                }
                tracing::debug!(scenario = %rep.name, iteration = i, warmup = is_warmup, value = m.value, "run");
                if !is_warmup {
                    rep.samples.push(Sample {
                        ns: m.ns,
                        value: m.value,
                        detail: m.detail,
                    });
                }
            }
            Err(e) => {
                if let Some(reason) = skip_reason(&e) {
                    return skipped(rep, reason);
                }
                tracing::warn!(scenario = %rep.name, iteration = i, error = %e, "run failed");
                last_error = Some(e.to_string());
                rep.errors.push(RunError {
                    phase: if is_warmup { Phase::Warmup } else { Phase::Run },
                    iteration: i,
                    error: e.to_string(),
                });
                consecutive += 1;
                if consecutive >= MAX_CONSECUTIVE_FAILURES {
                    push_warning(
                        &mut rep,
                        format!("abandoned after {consecutive} consecutive failures"),
                    );
                    break;
                }
            }
        }
    }

    let values: Vec<f64> = rep.samples.iter().map(|s| s.value).collect();
    rep.stats = Stats::compute(&values);
    rep.status = if rep.samples.len() as u64 >= u64::from(cfg.runs) {
        ScenarioStatus::Ok
    } else if !rep.samples.is_empty() {
        ScenarioStatus::Partial
    } else {
        ScenarioStatus::Failed {
            error: last_error.unwrap_or_else(|| "no successful runs".into()),
        }
    };
    add_quality_warnings(&mut rep);
    tracing::info!(
        scenario = %rep.name,
        n = rep.samples.len(),
        median = rep.stats.as_ref().map(|s| s.median),
        "scenario done"
    );
    rep
}

fn add_quality_warnings(rep: &mut ScenarioReport) {
    let Some(st) = rep.stats.clone() else { return };
    if st.n > 0 && st.outliers.len() * 10 > st.n {
        push_warning(
            rep,
            format!(
                "{} of {} runs are outliers (> 10%): interference or caching effects likely",
                st.outliers.len(),
                st.n
            ),
        );
    }
    if let Some(cv) = st.cv() {
        if cv > 0.2 {
            push_warning(rep, format!("high variance: stddev/mean = {cv:.2} (> 0.2)"));
        }
    }
    if let Some(res) = rep.resolution_ms {
        if rep.unit == crate::Unit::Ms && st.median < 3.0 * res {
            push_warning(
                rep,
                format!("median {:.3} ms is < 3 × poll resolution {:.3} ms: result is quantization-limited", st.median, res),
            );
        }
    }
}

/// The per-run prepare hook. Errors here (other than skip reasons) invalidate the run.
/// Best-effort steps attach warnings instead of failing.
async fn prepare(
    ctx: &Ctx<'_>,
    sc: Scenario,
    setup: &Setup,
    rep: &mut ScenarioReport,
) -> Result<(), Error> {
    let b = ctx.backend;
    match (sc, setup) {
        (Scenario::Boot, _) => {
            with_timeout(SHUTDOWN_TIMEOUT, "shutdown() before boot", b.shutdown()).await
        }
        (Scenario::Launch, Setup::Launch(id)) => {
            if let Err(e) = with_timeout(
                SMALL_PREP_TIMEOUT,
                "terminate() before launch",
                b.terminate(id),
            )
            .await
            {
                push_warning(
                    rep,
                    format!("terminate before launch failed ({e}); the launch may have been warm"),
                );
            }
            Ok(())
        }
        (Scenario::TapToPixelChange, _) => {
            if let Err(e) = with_timeout(
                SMALL_PREP_TIMEOUT,
                "press_button(home)",
                b.press_button("home"),
            )
            .await
            {
                push_warning(
                    rep,
                    format!(
                        "home before tap failed ({e}); taps start from whatever screen is showing"
                    ),
                );
            }
            Ok(())
        }
        (Scenario::Build { clean: true }, Setup::Build(dir)) => {
            with_timeout(
                FS_PREP_TIMEOUT,
                "removing build outputs",
                clean_build_outputs(dir),
            )
            .await
        }
        _ => Ok(()),
    }
}

/// Remove `.build/` and `xtool/` under `dir`. Symlinks are refused (never followed).
async fn clean_build_outputs(dir: &Path) -> Result<(), Error> {
    for name in CLEAN_DIRS {
        let p = dir.join(name);
        match tokio::fs::symlink_metadata(&p).await {
            Ok(md) if md.file_type().is_symlink() => {
                return Err(Error::Config(format!(
                    "refusing to clean {}: it is a symlink",
                    p.display()
                )));
            }
            Ok(md) if md.is_dir() => {
                tracing::debug!(path = %p.display(), "removing build output");
                tokio::fs::remove_dir_all(&p).await?;
            }
            Ok(_) => {
                return Err(Error::Config(format!(
                    "refusing to clean {}: not a directory",
                    p.display()
                )));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// The timed operation. Untimed setup inside a run (tap baseline) happens before the clock.
async fn measure(
    ctx: &Ctx<'_>,
    sc: Scenario,
    setup: &Setup,
    rep: &mut ScenarioReport,
) -> Result<Measured, Error> {
    let b = ctx.backend;
    match (sc, setup) {
        (Scenario::Boot, _) => {
            let t = Instant::now();
            b.boot().await?;
            Ok(Measured::timed(elapsed_ns(t)))
        }
        (Scenario::Status, _) => {
            let t = Instant::now();
            let st = b.status().await?;
            Ok(Measured::timed(elapsed_ns(t)).with("ready", if st.ready { 1.0 } else { 0.0 }))
        }
        (Scenario::Install, Setup::Install(a)) => {
            let t = Instant::now();
            b.install(a).await?;
            Ok(Measured::timed(elapsed_ns(t)))
        }
        (Scenario::Launch, Setup::Launch(id)) => {
            let t = Instant::now();
            b.launch(id).await?;
            Ok(Measured::timed(elapsed_ns(t)))
        }
        (Scenario::Screenshot, _) => {
            let t = Instant::now();
            let s = b.screenshot().await?;
            let ns = elapsed_ns(t);
            if s.data.is_empty() {
                return Err(Error::protocol("backend returned an empty screenshot"));
            }
            Ok(Measured::timed(ns).with("bytes", s.data.len() as f64))
        }
        (Scenario::ScreenshotFps { seconds }, _) => {
            screenshot_fps(b, Duration::from_secs(u64::from(seconds))).await
        }
        (Scenario::TapToPixelChange, Setup::Tap(p)) => tap_to_change(b, *p, rep).await,
        (Scenario::UiTree, _) => {
            let t = Instant::now();
            let tree = b.ui_tree().await?;
            Ok(Measured::timed(elapsed_ns(t)).with("nodes", tree.count() as f64))
        }
        (Scenario::Build { .. }, Setup::Build(dir)) => {
            let req = macbox_build::BuildRequest {
                project_dir: dir.clone(),
                ..Default::default()
            };
            let t = Instant::now();
            macbox_build::build(ctx.mc, &req).await?;
            Ok(Measured::timed(elapsed_ns(t)))
        }
        // resolve_setup guarantees the pairing; anything else is an internal mismatch.
        _ => Err(Error::Config(format!(
            "internal: scenario {sc} has no resolved input"
        ))),
    }
}

async fn screenshot_fps(b: &dyn DeviceBackend, window: Duration) -> Result<Measured, Error> {
    let t = Instant::now();
    let mut count = 0u32;
    let mut max_call_ns = 0u64;
    while t.elapsed() < window && count < MAX_POLLS {
        let c = Instant::now();
        let s = with_timeout(
            SCREENSHOT_CALL_TIMEOUT,
            "screenshot() in fps window",
            b.screenshot(),
        )
        .await?;
        max_call_ns = max_call_ns.max(elapsed_ns(c));
        if s.data.is_empty() {
            return Err(Error::protocol("backend returned an empty screenshot"));
        }
        count += 1;
    }
    let ns = elapsed_ns(t);
    if count == 0 || ns == 0 {
        return Err(Error::protocol("no screenshots captured in the fps window"));
    }
    let fps = f64::from(count) / (ns as f64 / 1e9);
    Ok(Measured {
        ns,
        value: fps,
        detail: BTreeMap::new(),
        resolution_ms: None,
    }
    .with("captures", f64::from(count))
    .with("mean_call_ms", ns_to_ms(ns) / f64::from(count))
    .with("max_call_ms", ns_to_ms(max_call_ns)))
}

/// 64-bit FNV-1a over the encoded image bytes (stable across processes, no dependencies).
pub(crate) fn fnv1a64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn frame_key(s: &Screenshot) -> (usize, u64) {
    (s.data.len(), fnv1a64(&s.data))
}

async fn tap_to_change(
    b: &dyn DeviceBackend,
    at: macbox_core::Point,
    rep: &mut ScenarioReport,
) -> Result<Measured, Error> {
    // Untimed: wait for two consecutive identical frames (or the settle budget).
    let settle_deadline = Instant::now() + SETTLE_BUDGET;
    let mut baseline = frame_key(
        &with_timeout(
            SCREENSHOT_CALL_TIMEOUT,
            "baseline screenshot()",
            b.screenshot(),
        )
        .await?,
    );
    let mut settled = false;
    let mut polls = 0u32;
    // At least one comparison always happens, even when a single capture outlasts the budget.
    while polls == 0 || (Instant::now() < settle_deadline && polls < MAX_POLLS) {
        let next = frame_key(
            &with_timeout(
                SCREENSHOT_CALL_TIMEOUT,
                "settle screenshot()",
                b.screenshot(),
            )
            .await?,
        );
        polls += 1;
        if next == baseline {
            settled = true;
            break;
        }
        baseline = next;
    }
    if !settled {
        push_warning(
            rep,
            format!("screen did not settle within {} s before a tap; byte-change detection may fire on unrelated updates", SETTLE_BUDGET.as_secs()),
        );
    }

    // Timed: tap, then poll at the maximum rate until the bytes differ.
    let t = Instant::now();
    let deadline = t + TAP_CHANGE_TIMEOUT;
    b.tap(at).await?;
    let tap_ns = elapsed_ns(t);
    let mut polls = 0u32;
    let mut max_poll_ns = 0u64;
    loop {
        let now = Instant::now();
        if now >= deadline || polls >= MAX_POLLS {
            return Err(Error::Timeout(
                TAP_CHANGE_TIMEOUT,
                format!("no screen change after tap ({polls} polls)"),
            ));
        }
        let shot = match timeout(deadline - now, b.screenshot()).await {
            Ok(r) => r?,
            Err(_) => {
                return Err(Error::Timeout(
                    TAP_CHANGE_TIMEOUT,
                    format!("no screen change after tap ({polls} polls)"),
                ))
            }
        };
        let poll_ns = elapsed_ns(now);
        max_poll_ns = max_poll_ns.max(poll_ns);
        polls += 1;
        if frame_key(&shot) != baseline {
            let ns = elapsed_ns(t);
            let mut m = Measured::timed(ns)
                .with("tap_rpc_ms", ns_to_ms(tap_ns))
                .with("polls", f64::from(polls))
                .with("poll_ms", ns_to_ms(poll_ns));
            m.resolution_ms = Some(ns_to_ms(max_poll_ns));
            return Ok(m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_known_vectors() {
        // Published FNV-1a 64 test vectors.
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[tokio::test]
    async fn clean_build_outputs_removes_only_known_dirs() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".build/debug")).unwrap();
        std::fs::write(d.path().join(".build/debug/x.o"), b"x").unwrap();
        std::fs::create_dir_all(d.path().join("xtool")).unwrap();
        std::fs::create_dir_all(d.path().join("Sources")).unwrap();
        clean_build_outputs(d.path()).await.unwrap();
        assert!(!d.path().join(".build").exists());
        assert!(!d.path().join("xtool").exists());
        assert!(d.path().join("Sources").exists());
        // Idempotent when absent.
        clean_build_outputs(d.path()).await.unwrap();
        // A regular file in place of a dir is refused, not deleted.
        std::fs::write(d.path().join("xtool"), b"keep").unwrap();
        assert!(clean_build_outputs(d.path()).await.is_err());
        assert!(d.path().join("xtool").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn clean_build_outputs_refuses_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        std::fs::write(target.path().join("precious"), b"1").unwrap();
        std::os::unix::fs::symlink(target.path(), d.path().join(".build")).unwrap();
        assert!(clean_build_outputs(d.path()).await.is_err());
        assert!(target.path().join("precious").exists());
    }
}
