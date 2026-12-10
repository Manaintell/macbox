//! End-to-end tests of `macbox_bench::run` against a deterministic in-process fake backend.
//!
//! Device tests run with tokio's clock paused (`start_paused`), so every `sleep` in the fake
//! advances virtual time exactly and measured durations are exact.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use macbox_bench::{
    compare_markdown, from_json, run, to_json, to_markdown, BenchConfig, BenchReport, EnvInfo,
    HostInfo, Phase, Scenario, ScenarioStatus, Unit, Versions,
};
use macbox_core::{
    Artifact, BackendStatus, DeviceBackend, Error, LogLine, LogQuery, Platform, Point, Result,
    Screenshot, Swipe, UiNode,
};
use tokio::time::{sleep, Instant};

#[derive(Default)]
struct Fake {
    /// Per-operation delay sequences in ms, cycled by call index. Missing => 1 ms.
    delays: HashMap<&'static str, Vec<u64>>,
    unsupported: HashSet<&'static str>,
    /// Operations that fail with `Error::ToolMissing`.
    tool_missing: HashSet<&'static str>,
    /// Call indices (0-based, per operation) that fail with a protocol error.
    fail_calls: HashMap<&'static str, HashSet<u32>>,
    /// Screen changes this long after a tap; `None` = never changes.
    change_after: Option<Duration>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    calls: HashMap<&'static str, u32>,
    log: Vec<&'static str>,
    tapped_at: Option<Instant>,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            change_after: Some(Duration::from_millis(120)),
            ..Default::default()
        }
    }
    fn delay(mut self, op: &'static str, ms: &[u64]) -> Fake {
        self.delays.insert(op, ms.to_vec());
        self
    }
    fn unsupported(mut self, op: &'static str) -> Fake {
        self.unsupported.insert(op);
        self
    }
    fn fail(mut self, op: &'static str, calls: &[u32]) -> Fake {
        self.fail_calls.insert(op, calls.iter().copied().collect());
        self
    }
    fn calls(&self, op: &str) -> u32 {
        self.state
            .lock()
            .unwrap()
            .calls
            .get(op)
            .copied()
            .unwrap_or(0)
    }
    fn log(&self) -> Vec<&'static str> {
        self.state.lock().unwrap().log.clone()
    }

    /// Common op handling: record, check unsupported/failure, sleep the configured delay.
    async fn op(&self, op: &'static str) -> Result<()> {
        let idx = {
            let mut st = self.state.lock().unwrap();
            st.log.push(op);
            let c = st.calls.entry(op).or_insert(0);
            let idx = *c;
            *c += 1;
            idx
        };
        if self.tool_missing.contains(op) {
            return Err(Error::tool_missing("xcrun", "install Xcode"));
        }
        if self.unsupported.contains(op) {
            return Err(Error::unsupported("fake", op));
        }
        let d = self
            .delays
            .get(op)
            .filter(|v| !v.is_empty())
            .map(|v| v[idx as usize % v.len()])
            .unwrap_or(1);
        sleep(Duration::from_millis(d)).await;
        if self.fail_calls.get(op).is_some_and(|s| s.contains(&idx)) {
            return Err(Error::protocol(format!("{op} call {idx} failed")));
        }
        Ok(())
    }
}

fn png(tag: &[u8]) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    v.extend_from_slice(&390u32.to_be_bytes());
    v.extend_from_slice(&844u32.to_be_bytes());
    v.extend_from_slice(tag);
    v
}

#[async_trait]
impl DeviceBackend for Fake {
    fn name(&self) -> &str {
        "fake"
    }
    async fn boot(&self) -> Result<()> {
        self.op("boot").await
    }
    async fn status(&self) -> Result<BackendStatus> {
        self.op("status").await?;
        Ok(BackendStatus {
            backend: "fake".into(),
            platform: Platform::Ios,
            ready: true,
            detail: String::new(),
        })
    }
    async fn install(&self, a: &Artifact) -> Result<()> {
        assert_eq!(a.platform, Platform::Ios);
        self.op("install").await
    }
    async fn launch(&self, _bundle_id: &str) -> Result<()> {
        self.op("launch").await
    }
    async fn terminate(&self, _bundle_id: &str) -> Result<()> {
        self.op("terminate").await
    }
    async fn screenshot(&self) -> Result<Screenshot> {
        // Content is decided when the capture starts.
        let changed = {
            let st = self.state.lock().unwrap();
            match (st.tapped_at, self.change_after) {
                (Some(t), Some(d)) => Instant::now() >= t + d,
                _ => false,
            }
        };
        self.op("screenshot").await?;
        Ok(Screenshot::from_bytes(png(if changed {
            b"changed"
        } else {
            b"home"
        })))
    }
    async fn tap(&self, _at: Point) -> Result<()> {
        self.op("tap").await?;
        self.state.lock().unwrap().tapped_at = Some(Instant::now());
        Ok(())
    }
    async fn swipe(&self, _s: Swipe) -> Result<()> {
        self.op("swipe").await
    }
    async fn type_text(&self, _t: &str) -> Result<()> {
        self.op("type_text").await
    }
    async fn press_button(&self, _b: &str) -> Result<()> {
        self.op("press_button").await?;
        self.state.lock().unwrap().tapped_at = None;
        Ok(())
    }
    async fn ui_tree(&self) -> Result<UiNode> {
        self.op("ui_tree").await?;
        Ok(UiNode {
            role: "Application".into(),
            children: vec![UiNode {
                role: "Button".into(),
                ..Default::default()
            }],
            ..Default::default()
        })
    }
    async fn logs(&self, _q: &LogQuery) -> Result<Vec<LogLine>> {
        self.op("logs").await?;
        Ok(Vec::new())
    }
    async fn shutdown(&self) -> Result<()> {
        self.op("shutdown").await
    }
}

fn env() -> EnvInfo {
    EnvInfo {
        backend: "fake".into(),
        host: HostInfo {
            os: "linux".into(),
            arch: "aarch64".into(),
            cpu_model: Some("Test CPU".into()),
            cpus: Some(8),
            mem_mb: Some(16384),
            kernel: Some("6.9.0".into()),
        },
        versions: Versions {
            macbox: "0.1.0".into(),
            macbox_git_sha: None,
            qemu: Some("QEMU 9.2.0".into()),
        },
        notes: vec!["unit test".into()],
    }
}

fn cfg(scenarios: Vec<Scenario>, warmup: u32, runs: u32) -> BenchConfig {
    BenchConfig {
        warmup,
        runs,
        scenarios,
        bundle_id: None,
        artifact: None,
        project_dir: None,
        tap_point: None,
    }
}

async fn bench(fake: Arc<Fake>, c: &BenchConfig) -> BenchReport {
    run(fake, c, &env()).await
}

#[tokio::test(start_paused = true)]
async fn deterministic_samples_and_warmup_discarded() {
    let fake = Arc::new(Fake::new().delay("status", &[7]));
    let r = bench(fake.clone(), &cfg(vec![Scenario::Status], 2, 5)).await;
    let s = &r.scenarios[0];
    assert_eq!(s.status, ScenarioStatus::Ok);
    assert_eq!(fake.calls("status"), 7, "2 warmup + 5 measured");
    assert_eq!(s.samples.len(), 5);
    assert!(s
        .samples
        .iter()
        .all(|x| x.ns == 7_000_000 && x.value == 7.0));
    let st = s.stats.as_ref().unwrap();
    assert_eq!(
        (st.n, st.median, st.mean, st.min, st.max),
        (5, 7.0, 7.0, 7.0, 7.0)
    );
    assert_eq!(st.stddev, Some(0.0));
    assert_eq!(st.p95, None, "p95 needs n >= 20");
    assert!(st.outliers.is_empty());
    assert_eq!(s.unit, Unit::Ms);
}

#[tokio::test(start_paused = true)]
async fn stats_from_known_delays_and_p95_at_20_runs() {
    // Warmup uses the first 2 delays (100, 100); measured runs see 1..=20 ms.
    let mut delays = vec![100, 100];
    delays.extend(1..=20);
    let fake = Arc::new(Fake::new().delay("screenshot", &delays));
    let r = bench(fake, &cfg(vec![Scenario::Screenshot], 2, 20)).await;
    let s = &r.scenarios[0];
    let st = s.stats.as_ref().unwrap();
    assert_eq!(st.n, 20);
    assert_eq!(st.median, 10.5);
    assert_eq!(st.mean, 10.5);
    assert_eq!((st.min, st.max), (1.0, 20.0));
    assert_eq!(st.p95, Some(19.0), "nearest rank ceil(0.95*20)=19");
    let sd = st.stddev.unwrap();
    assert!(
        (sd - 35f64.sqrt()).abs() < 1e-9,
        "sample sd of 1..=20 is sqrt(35), got {sd}"
    );
    assert_eq!(
        s.samples[0].detail.get("bytes").copied(),
        Some(png(b"home").len() as f64)
    );
}

#[tokio::test(start_paused = true)]
async fn outlier_flagged_not_dropped() {
    let fake = Arc::new(Fake::new().delay("status", &[10, 11, 10, 12, 11, 10, 11, 10, 12, 500]));
    let r = bench(fake, &cfg(vec![Scenario::Status], 0, 10)).await;
    let s = &r.scenarios[0];
    let st = s.stats.as_ref().unwrap();
    assert_eq!(st.n, 10, "outlier kept");
    assert_eq!(st.outliers, vec![9]);
    assert_eq!(st.max, 500.0);
    assert!(
        s.warnings.iter().any(|w| w.contains("high variance")),
        "{:?}",
        s.warnings
    );
}

#[tokio::test(start_paused = true)]
async fn unsupported_and_missing_inputs_are_skipped_with_reasons() {
    let fake = Arc::new(Fake::new().unsupported("ui_tree"));
    let r = bench(
        fake.clone(),
        &cfg(
            vec![
                Scenario::UiTree,
                Scenario::Install,
                Scenario::Launch,
                Scenario::TapToPixelChange,
                Scenario::Build { clean: false },
                Scenario::Status,
            ],
            1,
            3,
        ),
    )
    .await;
    let reason = |name: &str| match &r.scenario(name).unwrap().status {
        ScenarioStatus::Skipped { reason } => reason.clone(),
        other => panic!("{name}: expected skipped, got {other:?}"),
    };
    assert!(reason("ui_tree").contains("unsupported by backend 'fake': ui_tree"));
    assert!(reason("install").contains("no artifact"));
    assert!(reason("launch").contains("no bundle id"));
    assert!(reason("tap_to_pixel_change").contains("no tap point"));
    assert!(reason("build_incremental").contains("no project dir"));
    assert_eq!(
        r.scenario("status").unwrap().status,
        ScenarioStatus::Ok,
        "later scenarios still run"
    );
    assert_eq!(
        fake.calls("ui_tree"),
        1,
        "stops after the first unsupported call"
    );
    assert!(r.scenario("ui_tree").unwrap().stats.is_none());
}

#[tokio::test(start_paused = true)]
async fn failures_are_recorded_partial_and_abandoned() {
    // launch call 0 is the warmup; call 2 is measured run #2.
    let fake = Arc::new(
        Fake::new()
            .delay("launch", &[30])
            .fail("launch", &[0, 2])
            .fail("ui_tree", &[0, 1, 2, 3, 4]),
    );
    let mut c = cfg(vec![Scenario::Launch, Scenario::UiTree], 1, 4);
    c.bundle_id = Some("com.example.app".into());
    let r = bench(fake.clone(), &c).await;

    let l = r.scenario("launch").unwrap();
    assert_eq!(l.status, ScenarioStatus::Partial);
    assert_eq!(l.samples.len(), 3);
    assert_eq!(l.errors.len(), 2);
    assert_eq!(
        (l.errors[0].phase, l.errors[0].iteration),
        (Phase::Warmup, 0)
    );
    assert_eq!((l.errors[1].phase, l.errors[1].iteration), (Phase::Run, 2));
    assert_eq!(
        fake.calls("terminate"),
        5,
        "prepare runs before every iteration"
    );
    assert!(l.samples.iter().all(|s| s.value == 30.0));

    let u = r.scenario("ui_tree").unwrap();
    assert!(
        matches!(&u.status, ScenarioStatus::Failed { error } if error.contains("ui_tree call 2 failed"))
    );
    assert_eq!(
        fake.calls("ui_tree"),
        3,
        "abandoned after 3 consecutive failures"
    );
    assert!(u.warnings.iter().any(|w| w.contains("abandoned")));
}

#[tokio::test(start_paused = true)]
async fn terminate_failure_before_launch_is_a_warning() {
    let fake = Arc::new(Fake::new().unsupported("terminate"));
    let mut c = cfg(vec![Scenario::Launch], 0, 2);
    c.bundle_id = Some("com.example.app".into());
    let r = bench(fake, &c).await;
    let l = &r.scenarios[0];
    assert_eq!(l.status, ScenarioStatus::Ok);
    assert_eq!(l.warnings.len(), 1, "deduplicated: {:?}", l.warnings);
    assert!(l.warnings[0].contains("may have been warm"));
}

#[tokio::test(start_paused = true)]
async fn boot_prepares_with_shutdown_and_skips_without_it() {
    let fake = Arc::new(Fake::new().delay("boot", &[1500]));
    let r = bench(fake.clone(), &cfg(vec![Scenario::Boot], 1, 2)).await;
    assert_eq!(
        r.scenarios[0]
            .samples
            .iter()
            .map(|s| s.value)
            .collect::<Vec<_>>(),
        vec![1500.0, 1500.0]
    );
    assert_eq!(
        fake.log(),
        vec!["shutdown", "boot", "shutdown", "boot", "shutdown", "boot"]
    );

    let fake = Arc::new(Fake::new().unsupported("shutdown"));
    let r = bench(fake.clone(), &cfg(vec![Scenario::Boot], 1, 2)).await;
    assert!(
        matches!(&r.scenarios[0].status, ScenarioStatus::Skipped { reason } if reason.contains("prepare step unsupported"))
    );
    assert_eq!(
        fake.calls("boot"),
        0,
        "never times an idempotent boot of a running device"
    );
}

#[tokio::test(start_paused = true)]
async fn install_builds_artifact_from_config() {
    let fake = Arc::new(Fake::new().delay("install", &[250]));
    let mut c = cfg(vec![Scenario::Install], 0, 3);
    c.artifact = Some("/tmp/App.ipa".into());
    let r = bench(fake.clone(), &c).await;
    assert_eq!(r.scenarios[0].stats.as_ref().unwrap().median, 250.0);
    assert_eq!(
        fake.calls("status"),
        0,
        ".ipa implies iOS without asking the backend"
    );
}

#[tokio::test(start_paused = true)]
async fn tap_to_pixel_change_measures_first_changed_frame() {
    let fake = Arc::new(
        Fake::new()
            .delay("screenshot", &[10])
            .delay("tap", &[5])
            .delay("press_button", &[3]),
    );
    let mut c = cfg(vec![Scenario::TapToPixelChange], 1, 3);
    c.tap_point = Some(Point { x: 100.0, y: 200.0 });
    let r = bench(fake.clone(), &c).await;
    let s = &r.scenarios[0];
    assert_eq!(s.status, ScenarioStatus::Ok, "{:?}", s.errors);
    // tap 5 ms; change visible 120 ms after the tap returns; polls are 10 ms back to back,
    // content decided at capture start: first changed capture starts at t=5+120=125 -> ends 135.
    for smp in &s.samples {
        assert_eq!(smp.value, 135.0, "{smp:?}");
        assert_eq!(smp.detail["tap_rpc_ms"], 5.0);
        assert_eq!(smp.detail["polls"], 13.0);
        assert_eq!(smp.detail["poll_ms"], 10.0);
    }
    assert_eq!(s.resolution_ms, Some(10.0));
    assert_eq!(fake.calls("press_button"), 4, "home before every iteration");
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
}

#[tokio::test(start_paused = true)]
async fn tap_without_change_times_out_after_10s() {
    let mut f = Fake::new().delay("screenshot", &[50]);
    f.change_after = None;
    let fake = Arc::new(f);
    let mut c = cfg(vec![Scenario::TapToPixelChange], 0, 2);
    c.tap_point = Some(Point { x: 1.0, y: 1.0 });
    let t = Instant::now();
    let r = bench(fake, &c).await;
    let s = &r.scenarios[0];
    assert!(
        matches!(&s.status, ScenarioStatus::Failed { error } if error.contains("no screen change"))
    );
    assert_eq!(s.errors.len(), 2);
    assert!(
        s.samples.is_empty(),
        "a timeout is an error, not a 10 s sample"
    );
    // Two runs, each ≈ settle (2 shots) + 10 s budget.
    assert!(t.elapsed() < Duration::from_secs(25));
}

#[tokio::test(start_paused = true)]
async fn screenshot_fps_is_exact_with_fixed_call_cost() {
    let fake = Arc::new(Fake::new().delay("screenshot", &[20]));
    let r = bench(
        fake,
        &cfg(vec![Scenario::ScreenshotFps { seconds: 1 }], 0, 2),
    )
    .await;
    let s = &r.scenarios[0];
    assert_eq!(s.unit, Unit::Fps);
    for smp in &s.samples {
        assert_eq!(smp.detail["captures"], 50.0);
        assert_eq!(smp.ns, 1_000_000_000);
        assert_eq!(smp.value, 50.0);
    }
}

#[tokio::test(start_paused = true)]
async fn hanging_call_times_out_and_is_recorded() {
    let fake = Arc::new(Fake::new().delay("status", &[3_600_000]));
    let r = bench(fake, &cfg(vec![Scenario::Status], 0, 2)).await;
    let s = &r.scenarios[0];
    assert!(matches!(&s.status, ScenarioStatus::Failed { error } if error.contains("timed out")));
    assert_eq!(s.errors.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn json_round_trip_and_null_p95() {
    let fake = Arc::new(
        Fake::new()
            .delay("status", &[3, 4, 6])
            .unsupported("ui_tree"),
    );
    let mut c = cfg(
        vec![
            Scenario::Status,
            Scenario::UiTree,
            Scenario::ScreenshotFps { seconds: 1 },
        ],
        1,
        3,
    );
    c.tap_point = Some(Point { x: 1.5, y: 2.25 });
    let r = bench(fake, &c).await;
    let j = to_json(&r);
    assert!(
        j.contains("\"p95\": null"),
        "p95 must be an explicit null below 20 runs"
    );
    assert!(j.contains("\"schema_version\": 1"));
    assert!(j.contains("\"kind\": \"screenshot_fps\""));
    let back = from_json(&j).unwrap();
    assert_eq!(back, r);
    assert!(from_json("{}").is_err());
    assert!(from_json("not json").is_err());
}

#[tokio::test(start_paused = true)]
async fn markdown_and_comparison() {
    let a = bench(
        Arc::new(Fake::new().delay("status", &[10])),
        &cfg(vec![Scenario::Status, Scenario::UiTree], 0, 3),
    )
    .await;
    let mut b = bench(
        Arc::new(Fake::new().delay("status", &[20]).unsupported("ui_tree")),
        &cfg(vec![Scenario::Status, Scenario::UiTree], 0, 3),
    )
    .await;
    b.env.backend = "fake-kvm".into();

    let md = to_markdown(&a);
    assert!(md.contains("| scenario | status | n | median | p95 |"));
    assert!(
        md.contains("| status | ok | 3/3 | 10.0 | — | 10.0 ± 0 | 10.0 – 10.0 | 0 | ms |"),
        "{md}"
    );
    assert!(md.contains("## Method"));
    assert!(md.contains("Test CPU (8 logical CPUs)"));

    let mdb = to_markdown(&b);
    assert!(mdb.contains("## Skipped"));
    assert!(mdb.contains("**ui_tree**: unsupported by backend"));

    let cmp = compare_markdown(&[a.clone(), b.clone()]);
    assert!(
        cmp.contains("| scenario | fake | fake-kvm | fake-kvm / fake |"),
        "{cmp}"
    );
    assert!(
        cmp.contains("| status | 10.0 ms n=3 | 20.0 ms n=3 | 2.00× |"),
        "{cmp}"
    );
    assert!(
        cmp.contains("| ui_tree | 1.00 ms n=3 | skipped | — |"),
        "{cmp}"
    );

    let mut c = b.clone();
    c.env.host.cpu_model = Some("Other CPU".into());
    let cmp2 = compare_markdown(&[a.clone(), c]);
    assert!(cmp2.contains("Hosts differ"));
    assert!(!cmp2.contains(" / fake |"));

    let dup = compare_markdown(&[a.clone(), a]);
    assert!(dup.contains("| fake | fake #2 |"), "{dup}");
    assert!(compare_markdown(&[]).contains("No reports"));
}

#[tokio::test(start_paused = true)]
async fn zero_runs_skips() {
    let fake = Arc::new(Fake::new());
    let r = bench(fake.clone(), &cfg(vec![Scenario::Status], 3, 0)).await;
    assert!(matches!(
        &r.scenarios[0].status,
        ScenarioStatus::Skipped { .. }
    ));
    assert_eq!(fake.calls("status"), 0);
}

// Real filesystem + real process spawning: not paused.
#[tokio::test]
async fn build_scenarios_on_bad_projects_fail_or_skip_cleanly() {
    let empty = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake::new());
    let mut c = cfg(
        vec![
            Scenario::Build { clean: false },
            Scenario::Build { clean: true },
        ],
        0,
        2,
    );
    c.project_dir = Some(empty.path().to_path_buf());
    let r = bench(fake.clone(), &c).await;
    let incr = r.scenario("build_incremental").unwrap();
    assert!(
        matches!(&incr.status, ScenarioStatus::Failed { .. }),
        "{:?}",
        incr.status
    );
    assert_eq!(incr.errors.len(), 2);
    let clean = r.scenario("build_clean").unwrap();
    assert!(
        matches!(&clean.status, ScenarioStatus::Skipped { reason } if reason.contains("cannot detect project kind"))
    );

    // Cargo projects: clean builds are refused before anything is deleted.
    let cargo = tempfile::tempdir().unwrap();
    std::fs::write(
        cargo.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::create_dir(cargo.path().join(".build")).unwrap();
    let mut c = cfg(vec![Scenario::Build { clean: true }], 0, 1);
    c.project_dir = Some(cargo.path().to_path_buf());
    let r = bench(fake.clone(), &c).await;
    assert!(
        matches!(&r.scenarios[0].status, ScenarioStatus::Skipped { reason } if reason.contains("Cargo"))
    );
    assert!(cargo.path().join(".build").exists());

    // Electron projects: clean builds are refused too (outputs live in dist/, not .build/).
    let electron = tempfile::tempdir().unwrap();
    std::fs::write(
        electron.path().join("package.json"),
        r#"{"name":"e","devDependencies":{"electron":"^38.0.0"}}"#,
    )
    .unwrap();
    std::fs::create_dir(electron.path().join(".build")).unwrap();
    let mut c = cfg(vec![Scenario::Build { clean: true }], 0, 1);
    c.project_dir = Some(electron.path().to_path_buf());
    let r = bench(fake.clone(), &c).await;
    assert!(
        matches!(&r.scenarios[0].status, ScenarioStatus::Skipped { reason } if reason.contains("Electron"))
    );
    assert!(electron.path().join(".build").exists());
    assert_eq!(
        fake.log(),
        Vec::<&str>::new(),
        "build never touches the device"
    );
}

#[tokio::test(start_paused = true)]
async fn tool_missing_is_a_skip_and_floats_round_trip() {
    let mut f = Fake::new().delay("status", &[3, 4, 6]);
    f.tool_missing.insert("screenshot");
    let fake = Arc::new(f);
    let r = bench(
        fake,
        &cfg(vec![Scenario::Screenshot, Scenario::Status], 0, 3),
    )
    .await;
    assert!(matches!(&r.scenarios[0].status,
        ScenarioStatus::Skipped { reason } if reason.contains("required tool 'xcrun' not found")));
    // mean 13/3 and sd sqrt(7/3) are not exactly representable: must survive JSON bit-exactly.
    let st = r.scenarios[1].stats.clone().unwrap();
    assert!((st.mean - 13.0 / 3.0).abs() < 1e-12);
    let back = from_json(&to_json(&r)).unwrap();
    assert_eq!(
        back.scenarios[1].stats.as_ref().unwrap().mean.to_bits(),
        st.mean.to_bits()
    );
    assert_eq!(
        back.scenarios[1]
            .stats
            .as_ref()
            .unwrap()
            .stddev
            .unwrap()
            .to_bits(),
        st.stddev.unwrap().to_bits()
    );
    assert_eq!(back, r);
}
