//! `macbox bench`: run [`macbox_bench`] against the selected backend, or compare saved reports.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use macbox_bench::{BenchConfig, BenchReport, EnvInfo, Scenario, ScenarioStatus};
use macbox_core::{DeviceBackend, Error, MacboxConfig, Point};
use serde_json::{json, Value};

use crate::cli::BenchArgs;
use crate::commands::Outcome;
use crate::exit;

/// Largest report file `--compare` reads.
const MAX_REPORT_BYTES: u64 = 64 * 1024 * 1024;
/// Upper bounds that keep a typo (`--runs 1000000`) from running for days.
const MAX_RUNS: u32 = 10_000;
const MAX_WARMUP: u32 = 1_000;

/// Parse `--scenario` values: repeatable, each comma-separated (`boot,screenshot`).
pub fn parse_scenarios(items: &[String]) -> Result<Vec<Scenario>, Error> {
    let mut out = Vec::new();
    for item in items {
        for name in item.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let sc: Scenario = name.parse()?;
            if !out.contains(&sc) {
                out.push(sc);
            }
        }
    }
    Ok(out)
}

/// Parse `--tap X,Y` (device points, finite and non-negative).
pub fn parse_tap(s: &str) -> Result<Point, Error> {
    let bad = || Error::Config(format!("--tap expects X,Y in device points, got '{s}'"));
    let (x, y) = s.split_once(',').ok_or_else(bad)?;
    let x: f64 = x.trim().parse().map_err(|_| bad())?;
    let y: f64 = y.trim().parse().map_err(|_| bad())?;
    if !(x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0) {
        return Err(bad());
    }
    Ok(Point { x, y })
}

/// The [`BenchConfig`] for `args`. Without `--scenario`, the default set plus every scenario
/// whose input was given (`--artifact` => install, `--bundle-id` => launch, `--tap` => tap,
/// `--project` => incremental build).
pub fn bench_config(args: &BenchArgs) -> Result<BenchConfig, Error> {
    let defaults = BenchConfig::default();
    let runs = args.runs.unwrap_or(defaults.runs);
    let warmup = args.warmup.unwrap_or(defaults.warmup);
    if runs == 0 || runs > MAX_RUNS {
        return Err(Error::Config(format!(
            "--runs must be between 1 and {MAX_RUNS}, got {runs}"
        )));
    }
    if warmup > MAX_WARMUP {
        return Err(Error::Config(format!(
            "--warmup must be at most {MAX_WARMUP}, got {warmup}"
        )));
    }
    let tap_point = args.tap.as_deref().map(parse_tap).transpose()?;
    let mut scenarios = parse_scenarios(&args.scenarios)?;
    if scenarios.is_empty() {
        scenarios = defaults.scenarios;
        let mut add = |cond: bool, sc: Scenario| {
            if cond && !scenarios.contains(&sc) {
                scenarios.push(sc);
            }
        };
        add(args.artifact.is_some(), Scenario::Install);
        add(args.bundle_id.is_some(), Scenario::Launch);
        add(tap_point.is_some(), Scenario::TapToPixelChange);
        add(args.project.is_some(), Scenario::Build { clean: false });
    }
    Ok(BenchConfig {
        warmup,
        runs,
        scenarios,
        bundle_id: args.bundle_id.clone(),
        artifact: args.artifact.clone(),
        project_dir: args.project.clone(),
        tap_point,
    })
}

/// Read one saved report (size-capped).
fn load_report(path: &Path) -> anyhow::Result<BenchReport> {
    let meta = std::fs::metadata(path)
        .map_err(Error::Io)
        .with_context(|| format!("reading {}", path.display()))?;
    if meta.len() > MAX_REPORT_BYTES {
        return Err(Error::Config(format!(
            "{} is larger than {MAX_REPORT_BYTES} bytes; not a macbox bench report",
            path.display()
        ))
        .into());
    }
    let text = std::fs::read_to_string(path)
        .map_err(Error::Io)
        .with_context(|| format!("reading {}", path.display()))?;
    macbox_bench::from_json(&text)
        .map_err(|e| {
            Error::Config(format!(
                "{} is not a macbox bench report: {e}",
                path.display()
            ))
        })
        .map_err(Into::into)
}

fn write_file(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(Error::Io)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(path, text)
        .map_err(Error::Io)
        .with_context(|| format!("writing {}", path.display()))
}

/// `macbox bench --compare A.json B.json ...`: no config, no backend.
pub fn compare(paths: &[PathBuf], markdown_out: Option<&Path>) -> anyhow::Result<Outcome> {
    let reports = paths
        .iter()
        .map(|p| load_report(p))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let md = macbox_bench::compare_markdown(&reports);
    let mut written = Vec::new();
    if let Some(p) = markdown_out {
        write_file(p, &md)?;
        written.push(p.to_path_buf());
    }
    let backends: Vec<&str> = reports.iter().map(|r| r.env.backend.as_str()).collect();
    Ok(Outcome::new(
        json!({"reports": paths, "backends": backends, "markdown": md, "written": written}),
        md,
    ))
}

/// Where the Markdown summary goes: `--markdown`, else next to `--out` as `.md`.
pub fn markdown_path(args: &BenchArgs) -> Option<PathBuf> {
    args.markdown
        .clone()
        .or_else(|| args.out.as_ref().map(|o| o.with_extension("md")))
}

/// Run the benchmark against `backend` and write/print the report.
///
/// `qemu` (vphone) is the QEMU binary whose version is recorded. Exit code is
/// [`exit::ERROR`] when any scenario failed outright; skipped scenarios do not fail the run.
pub async fn run(
    backend: Arc<dyn DeviceBackend>,
    macbox_cfg: &MacboxConfig,
    args: &BenchArgs,
    qemu: Option<PathBuf>,
) -> anyhow::Result<Outcome> {
    let cfg = bench_config(args)?;
    if let (Some(out), Some(md)) = (&args.out, markdown_path(args)) {
        if out == &md {
            return Err(Error::Config(format!(
                "--out and the Markdown summary would both be written to {}",
                out.display()
            ))
            .into());
        }
    }
    let mut env = EnvInfo::detect(backend.name()).await;
    if let Some(q) = qemu {
        env.versions.qemu = macbox_bench::qemu_version(&q).await;
    }
    tracing::info!(
        backend = backend.name(),
        runs = cfg.runs,
        warmup = cfg.warmup,
        scenarios = cfg.scenarios.len(),
        "benchmark starting"
    );
    let report = macbox_bench::run_with_macbox_config(backend, &cfg, &env, macbox_cfg).await;
    report_outcome(&report, args)
}

/// Write the files and build the [`Outcome`] for a finished report.
pub fn report_outcome(report: &BenchReport, args: &BenchArgs) -> anyhow::Result<Outcome> {
    let json_text = macbox_bench::to_json(report);
    let md = macbox_bench::to_markdown(report);
    let mut written = Vec::new();
    if let Some(out) = &args.out {
        write_file(out, &json_text)?;
        written.push(out.clone());
    }
    if let Some(mdp) = markdown_path(args) {
        write_file(&mdp, &md)?;
        written.push(mdp);
    }
    let failed: Vec<&str> = report
        .scenarios
        .iter()
        .filter(|s| matches!(s.status, ScenarioStatus::Failed { .. }))
        .map(|s| s.name.as_str())
        .collect();
    let mut text = md.clone();
    for w in &written {
        text.push_str(&format!("\nwrote {}", w.display()));
    }
    if !failed.is_empty() {
        text.push_str(&format!("\nfailed scenarios: {}", failed.join(", ")));
    }
    let report_json: Value = serde_json::from_str(&json_text)?;
    Ok(Outcome {
        json: report_json,
        text,
        code: if failed.is_empty() {
            exit::OK
        } else {
            exit::ERROR
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args() -> BenchArgs {
        BenchArgs {
            runs: None,
            warmup: None,
            scenarios: Vec::new(),
            bundle_id: None,
            artifact: None,
            project: None,
            tap: None,
            out: None,
            markdown: None,
            compare: Vec::new(),
        }
    }

    #[test]
    fn scenarios_and_tap_parse() {
        let s = parse_scenarios(&["boot, screenshot".into(), "boot".into(), "tap".into()]).unwrap();
        assert_eq!(
            s,
            [
                Scenario::Boot,
                Scenario::Screenshot,
                Scenario::TapToPixelChange
            ]
        );
        assert!(parse_scenarios(&["warp-drive".into()]).is_err());
        assert_eq!(parse_tap(" 10 , 20.5").unwrap(), Point { x: 10.0, y: 20.5 });
        for bad in ["10", "a,b", "-1,2", "NaN,1", "1,inf"] {
            assert!(parse_tap(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn config_defaults_inputs_and_limits() {
        let c = bench_config(&args()).unwrap();
        assert_eq!(c, BenchConfig::default());
        let mut a = args();
        a.artifact = Some("A.ipa".into());
        a.bundle_id = Some("com.x".into());
        a.tap = Some("1,2".into());
        a.project = Some("p".into());
        let c = bench_config(&a).unwrap();
        for sc in [
            Scenario::Install,
            Scenario::Launch,
            Scenario::TapToPixelChange,
            Scenario::Build { clean: false },
        ] {
            assert!(c.scenarios.contains(&sc), "{sc:?}");
        }
        assert_eq!(c.tap_point, Some(Point { x: 1.0, y: 2.0 }));
        a.scenarios = vec!["status".into()];
        assert_eq!(bench_config(&a).unwrap().scenarios, [Scenario::Status]);
        a.runs = Some(0);
        assert!(bench_config(&a).is_err());
        a.runs = Some(MAX_RUNS + 1);
        assert!(bench_config(&a).is_err());
        a.runs = Some(3);
        a.warmup = Some(MAX_WARMUP + 1);
        assert!(bench_config(&a).is_err());
    }

    #[test]
    fn markdown_defaults_next_to_out() {
        let mut a = args();
        assert_eq!(markdown_path(&a), None);
        a.out = Some("res/r.json".into());
        assert_eq!(markdown_path(&a), Some(PathBuf::from("res/r.md")));
        a.markdown = Some("x.md".into());
        assert_eq!(markdown_path(&a), Some(PathBuf::from("x.md")));
    }

    #[test]
    fn compare_rejects_garbage_and_missing_files() {
        let d = tempfile::tempdir().unwrap();
        let junk = d.path().join("junk.json");
        std::fs::write(&junk, "{\"not\":\"a report\"}").unwrap();
        let e = compare(&[junk], None).unwrap_err();
        assert_eq!(exit::kind(&e), "config");
        let e = compare(&[d.path().join("missing.json")], None).unwrap_err();
        assert_eq!(exit::kind(&e), "io");
    }
}
