//! Report types, JSON (de)serialization and markdown rendering.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::env::EnvInfo;
use crate::stats::{Stats, OUTLIER_THRESHOLD, P95_MIN_SAMPLES};
use crate::{BenchConfig, Scenario};

/// Version of the JSON document produced by [`to_json`].
pub const SCHEMA_VERSION: u32 = 1;

/// Unit of a scenario's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// Milliseconds (lower is better).
    Ms,
    /// Frames (captures) per second (higher is better).
    Fps,
}

impl Unit {
    /// Short label, `ms` or `fps`.
    pub fn label(&self) -> &'static str {
        match self {
            Unit::Ms => "ms",
            Unit::Fps => "fps",
        }
    }
}

/// Outcome of one scenario.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ScenarioStatus {
    /// Every requested measured run succeeded.
    Ok,
    /// Some measured runs succeeded, some failed (see `errors`).
    Partial,
    /// Not run: the backend does not support it, a tool is missing, or input is missing.
    Skipped { reason: String },
    /// No measured run succeeded.
    Failed { error: String },
}

/// Which step of a run an error came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// The per-run prepare hook.
    Prepare,
    /// An unmeasured warmup run.
    Warmup,
    /// A measured run.
    Run,
}

/// One failed step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunError {
    pub phase: Phase,
    /// Iteration index counting warmups first (0-based).
    pub iteration: u32,
    pub error: String,
}

/// One measured run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Raw duration of the timed span in nanoseconds (monotonic clock).
    pub ns: u64,
    /// The value summarized in [`ScenarioReport::stats`], in [`ScenarioReport::unit`]
    /// (`ns / 1e6` for ms scenarios, captures/s for fps).
    pub value: f64,
    /// Scenario-specific extras, e.g. `bytes`, `nodes`, `captures`, `polls`, `poll_ms`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub detail: BTreeMap<String, f64>,
}

/// Results of one scenario.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScenarioReport {
    pub scenario: Scenario,
    /// [`Scenario::name`]; the key used by [`compare_markdown`].
    pub name: String,
    pub unit: Unit,
    pub status: ScenarioStatus,
    pub warmup: u32,
    pub runs_requested: u32,
    /// Measured runs that succeeded, in order.
    pub samples: Vec<Sample>,
    /// Summary of `samples[].value`; `None` when there are no samples.
    pub stats: Option<Stats>,
    /// For polling scenarios: the largest single poll duration seen (ms). The measured
    /// latency is an upper bound within this much of the true change time.
    pub resolution_ms: Option<f64>,
    pub errors: Vec<RunError>,
    pub warnings: Vec<String>,
}

/// A complete benchmark run of one backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchReport {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// RFC 3339 UTC wall-clock time the run started / finished (for humans; durations use
    /// the monotonic clock).
    pub started_at: String,
    pub finished_at: String,
    /// Total monotonic duration of the whole run, ms.
    pub total_ms: f64,
    pub env: EnvInfo,
    pub config: BenchConfig,
    pub scenarios: Vec<ScenarioReport>,
}

impl BenchReport {
    /// The scenario report with this [`Scenario::name`].
    pub fn scenario(&self, name: &str) -> Option<&ScenarioReport> {
        self.scenarios.iter().find(|s| s.name == name)
    }
}

/// Pretty-printed JSON of `report`. Never panics; on the (unreachable for finite data)
/// serialization error an `{"error": ...}` object is returned instead.
pub fn to_json(report: &BenchReport) -> String {
    serde_json::to_string_pretty(report).unwrap_or_else(|e| {
        serde_json::json!({ "error": format!("failed to serialize bench report: {e}") }).to_string()
    })
}

/// Parse a report written by [`to_json`].
///
/// # Errors
/// Malformed JSON or a document of a different shape.
pub fn from_json(s: &str) -> Result<BenchReport, serde_json::Error> {
    serde_json::from_str(s)
}

/// Format `v` with 3 significant figures (no scientific notation; large values keep all
/// integer digits).
pub(crate) fn sig3(v: f64) -> String {
    if !v.is_finite() {
        return "n/a".into();
    }
    if v == 0.0 {
        return "0".into();
    }
    let mag = v.abs().log10().floor() as i32;
    let decimals = (2 - mag).clamp(0, 9) as usize;
    format!("{v:.decimals$}")
}

fn opt(v: Option<String>) -> String {
    v.unwrap_or_else(|| "unknown".into())
}

fn md_escape(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

fn status_label(s: &ScenarioStatus) -> &'static str {
    match s {
        ScenarioStatus::Ok => "ok",
        ScenarioStatus::Partial => "partial",
        ScenarioStatus::Skipped { .. } => "skipped",
        ScenarioStatus::Failed { .. } => "failed",
    }
}

fn env_rows(out: &mut String, env: &EnvInfo) {
    let h = &env.host;
    let _ = writeln!(out, "| | |\n|---|---|");
    let _ = writeln!(out, "| backend | `{}` |", md_escape(&env.backend));
    let _ = writeln!(out, "| host | {} / {} |", h.os, h.arch);
    let _ = writeln!(
        out,
        "| cpu | {} ({} logical CPUs) |",
        md_escape(&opt(h.cpu_model.clone())),
        h.cpus.map(|c| c.to_string()).unwrap_or_else(|| "?".into())
    );
    let _ = writeln!(
        out,
        "| memory | {} |",
        h.mem_mb
            .map(|m| format!("{m} MiB"))
            .unwrap_or_else(|| "unknown".into())
    );
    let _ = writeln!(out, "| kernel | {} |", md_escape(&opt(h.kernel.clone())));
    let v = &env.versions;
    let _ = writeln!(
        out,
        "| macbox | {} (git {}) |",
        md_escape(&v.macbox),
        md_escape(&opt(v.macbox_git_sha.clone()))
    );
    let _ = writeln!(
        out,
        "| qemu | {} |",
        md_escape(v.qemu.as_deref().unwrap_or("n/a"))
    );
}

/// Render one report: environment, results table, skipped / errors / warnings, method.
pub fn to_markdown(report: &BenchReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# macbox bench: `{}`\n",
        md_escape(&report.env.backend)
    );
    let _ = writeln!(
        out,
        "Started {} · finished {} · total {} s · warmup {} · runs {} · schema v{}\n",
        report.started_at,
        report.finished_at,
        sig3(report.total_ms / 1000.0),
        report.config.warmup,
        report.config.runs,
        report.schema_version
    );

    let _ = writeln!(out, "## Environment\n");
    env_rows(&mut out, &report.env);
    if !report.env.notes.is_empty() {
        let _ = writeln!(out);
        for n in &report.env.notes {
            let _ = writeln!(out, "- {}", md_escape(n));
        }
    }

    let _ = writeln!(out, "\n## Results\n");
    let _ = writeln!(
        out,
        "| scenario | status | n | median | p95 | mean ± sd | min – max | outliers | unit |"
    );
    let _ = writeln!(out, "|---|---|---|---|---|---|---|---|---|");
    for s in &report.scenarios {
        let unit = s.unit.label();
        match &s.stats {
            Some(st) => {
                let p95 = st.p95.map(sig3).unwrap_or_else(|| "—".into());
                let sd = st.stddev.map(sig3).unwrap_or_else(|| "—".into());
                let _ = writeln!(
                    out,
                    "| {} | {} | {}/{} | {} | {} | {} ± {} | {} – {} | {} | {} |",
                    s.name,
                    status_label(&s.status),
                    st.n,
                    s.runs_requested,
                    sig3(st.median),
                    p95,
                    sig3(st.mean),
                    sd,
                    sig3(st.min),
                    sig3(st.max),
                    st.outliers.len(),
                    unit
                );
            }
            None => {
                let _ = writeln!(
                    out,
                    "| {} | {} | 0/{} | — | — | — | — | — | {} |",
                    s.name,
                    status_label(&s.status),
                    s.runs_requested,
                    unit
                );
            }
        }
    }
    let _ = writeln!(
        out,
        "\np95 is shown only when n ≥ {P95_MIN_SAMPLES}. Times are ms (lower is better); fps is captures/s (higher is better)."
    );

    let skipped: Vec<_> = report
        .scenarios
        .iter()
        .filter_map(|s| match &s.status {
            ScenarioStatus::Skipped { reason } => Some((s, reason)),
            _ => None,
        })
        .collect();
    if !skipped.is_empty() {
        let _ = writeln!(out, "\n## Skipped\n");
        for (s, r) in skipped {
            let _ = writeln!(out, "- **{}**: {}", s.name, md_escape(r));
        }
    }

    let with_errors: Vec<_> = report
        .scenarios
        .iter()
        .filter(|s| !s.errors.is_empty())
        .collect();
    if !with_errors.is_empty() {
        let _ = writeln!(out, "\n## Errors\n");
        for s in with_errors {
            for e in &s.errors {
                let phase = match e.phase {
                    Phase::Prepare => "prepare",
                    Phase::Warmup => "warmup",
                    Phase::Run => "run",
                };
                let _ = writeln!(
                    out,
                    "- **{}** ({phase}, iteration {}): {}",
                    s.name,
                    e.iteration,
                    md_escape(&e.error)
                );
            }
        }
    }

    let warned: Vec<_> = report
        .scenarios
        .iter()
        .filter(|s| !s.warnings.is_empty())
        .collect();
    if !warned.is_empty() {
        let _ = writeln!(out, "\n## Warnings\n");
        for s in warned {
            for w in &s.warnings {
                let _ = writeln!(out, "- **{}**: {}", s.name, md_escape(w));
            }
        }
    }

    let _ = writeln!(out, "\n## Method\n");
    let _ = writeln!(
        out,
        "hyperfine-style: per scenario {} warmup run(s) (discarded), then {} measured run(s), each preceded by its prepare step. \
Timer: monotonic clock, raw samples in ns in the JSON. Reported: median, mean ± sample sd (n−1), min–max, \
p95 (nearest rank, only n ≥ {P95_MIN_SAMPLES}), outliers = |modified Z| = |x − median| / MAD > {} (hyperfine's rule; \
flagged, never dropped). Failed runs are listed under Errors and excluded from the statistics.\n",
        report.config.warmup,
        report.config.runs,
        sig3(OUTLIER_THRESHOLD)
    );
    let _ = writeln!(out, "| scenario | measured span |\n|---|---|");
    for s in &report.scenarios {
        let res = s
            .resolution_ms
            .map(|r| format!(" (resolution ≤ {} ms)", sig3(r)))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "| {} | {}{} |",
            s.name,
            md_escape(s.scenario.method()),
            res
        );
    }
    if report
        .scenarios
        .iter()
        .any(|s| s.scenario == Scenario::TapToPixelChange)
    {
        let _ = writeln!(
            out,
            "\nTap-to-pixel-change compares the encoded screenshot bytes (FNV-1a hash), not decoded pixels: any \
byte change counts, so encoder noise, a blinking cursor or a clock tick can trigger early detection, and \
the value is an upper bound within one screenshot duration of the true change."
        );
    }
    out
}

fn cell(s: Option<&ScenarioReport>) -> String {
    match s {
        None => "—".into(),
        Some(s) => match (&s.stats, &s.status) {
            (Some(st), _) => {
                let mut c = format!("{} {}", sig3(st.median), s.unit.label());
                if let Some(p) = st.p95 {
                    let _ = write!(c, " (p95 {})", sig3(p));
                }
                let _ = write!(c, " n={}", st.n);
                c
            }
            (None, status) => status_label(status).to_string(),
        },
    }
}

/// Side-by-side comparison of several reports (typically one per backend).
///
/// One column per report (labelled by backend; duplicates get `#k`), one row per scenario
/// name in first-seen order, cells `median unit (p95) n=`. When every report has the same
/// [`EnvInfo::host_fingerprint`], ratio columns `X / first` (ratio of medians) are added;
/// otherwise ratios are omitted and the table says the hosts differ.
pub fn compare_markdown(reports: &[BenchReport]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# macbox bench comparison\n");
    if reports.is_empty() {
        let _ = writeln!(out, "No reports to compare.");
        return out;
    }

    let mut labels: Vec<String> = Vec::with_capacity(reports.len());
    for r in reports {
        let base = md_escape(&r.env.backend);
        let dup = labels
            .iter()
            .filter(|l| l.split(" #").next() == Some(base.as_str()))
            .count();
        labels.push(if dup == 0 {
            base
        } else {
            format!("{base} #{}", dup + 1)
        });
    }

    let _ = writeln!(out, "## Runs\n");
    let _ = writeln!(
        out,
        "| backend | host | started | warmup / runs | macbox |\n|---|---|---|---|---|"
    );
    for (l, r) in labels.iter().zip(reports) {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} / {} | {} ({}) |",
            l,
            md_escape(&r.env.host_fingerprint()),
            r.started_at,
            r.config.warmup,
            r.config.runs,
            md_escape(&r.env.versions.macbox),
            md_escape(
                r.env
                    .versions
                    .macbox_git_sha
                    .as_deref()
                    .unwrap_or("git unknown")
            )
        );
    }

    let first_fp = reports[0].env.host_fingerprint();
    let same_host =
        reports.len() > 1 && reports.iter().all(|r| r.env.host_fingerprint() == first_fp);

    let mut names: Vec<String> = Vec::new();
    for r in reports {
        for s in &r.scenarios {
            if !names.contains(&s.name) {
                names.push(s.name.clone());
            }
        }
    }

    let _ = writeln!(out, "\n## Medians\n");
    let mut header = String::from("| scenario |");
    let mut sep = String::from("|---|");
    for l in &labels {
        let _ = write!(header, " {l} |");
        sep.push_str("---|");
    }
    if same_host {
        for l in labels.iter().skip(1) {
            let _ = write!(header, " {l} / {} |", labels[0]);
            sep.push_str("---|");
        }
    }
    let _ = writeln!(out, "{header}\n{sep}");
    for name in &names {
        let mut row = format!("| {name} |");
        for r in reports {
            let _ = write!(row, " {} |", cell(r.scenario(name)));
        }
        if same_host {
            let base = reports[0]
                .scenario(name)
                .and_then(|s| s.stats.as_ref())
                .map(|s| s.median);
            for r in reports.iter().skip(1) {
                let other = r
                    .scenario(name)
                    .and_then(|s| s.stats.as_ref())
                    .map(|s| s.median);
                let ratio = match (other, base) {
                    (Some(o), Some(b)) if b != 0.0 && (o / b).is_finite() => {
                        format!("{}×", sig3(o / b))
                    }
                    _ => "—".into(),
                };
                let _ = write!(row, " {ratio} |");
            }
        }
        let _ = writeln!(out, "{row}");
    }

    let _ = writeln!(out);
    if reports.len() > 1 && !same_host {
        let _ = writeln!(
            out,
            "Hosts differ (see Runs), so no ratios are computed: numbers from different machines are not comparable."
        );
    } else if same_host {
        let _ = writeln!(
            out,
            "Same host fingerprint for all runs: ratios are median / median of the first column. For ms lower is better; for fps higher is better. No significance test is applied."
        );
    }
    out
}

/// Format a UNIX time (seconds + millis) as RFC 3339 UTC, e.g. `2026-12-10T08:00:00.123Z`.
pub(crate) fn rfc3339_utc(unix_secs: u64, millis: u32) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}.{:03}Z",
        millis.min(999)
    )
}

/// Current wall-clock time as RFC 3339 UTC.
pub(crate) fn now_rfc3339() -> String {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => rfc3339_utc(d.as_secs(), d.subsec_millis()),
        Err(_) => "1970-01-01T00:00:00.000Z".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sig3_formatting() {
        assert_eq!(sig3(0.0), "0");
        assert_eq!(sig3(1.23456), "1.23");
        assert_eq!(sig3(12.3456), "12.3");
        assert_eq!(sig3(123.456), "123");
        assert_eq!(sig3(12345.6), "12346");
        assert_eq!(sig3(0.012345), "0.0123");
        assert_eq!(sig3(-4.5678), "-4.57");
        assert_eq!(sig3(f64::NAN), "n/a");
    }

    #[test]
    fn rfc3339() {
        assert_eq!(rfc3339_utc(0, 0), "1970-01-01T00:00:00.000Z");
        // 2000-02-29T12:34:56Z = 951827696
        assert_eq!(rfc3339_utc(951_827_696, 7), "2000-02-29T12:34:56.007Z");
        // 2026-12-10T00:00:00Z = 1796860800
        assert_eq!(rfc3339_utc(1_796_860_800, 0), "2026-12-10T00:00:00.000Z");
        assert!(now_rfc3339().ends_with('Z'));
    }
}
