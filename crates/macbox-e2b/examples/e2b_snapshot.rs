//! Live E2B flow for app-ready snapshots, end to end:
//! prepare (build + launch the darling-notes app in-sandbox) -> checkpoint ->
//! restore x N (timed) -> type into each restored app and check `ADD <token>` ->
//! cleanup (kill sandboxes, delete snapshots, sweep the tag, verify nothing is left).
//!
//! ```sh
//! # key from E2B_API_KEY or ~/.e2b/config.json (projectApiKey); never printed
//! cargo run -p macbox-e2b --example e2b_snapshot                 # full flow
//! cargo run -p macbox-e2b --example e2b_snapshot -- --smoke      # 1 sandbox: run, files, kill
//! cargo run -p macbox-e2b --example e2b_snapshot -- --sweep TAG  # delete leftovers of TAG
//! cargo run -p macbox-e2b --example e2b_snapshot -- --stdin-probe  # SendInput vs StreamInput echo
//! ```
//! Options: `--template T` (default `macbox-darling-6g`), `--tag T` (default a random
//! `e2e<hex>` so runs never touch each other), `--restores N` (default 3),
//! `--json FILE` (write the report), `--macbox-bin PATH` (a Linux x86_64 `macbox` build,
//! or `MACBOX_LINUX_BIN`: enables the persistent MCP channel and its benchmark),
//! `--bench N` (calls per op, default 20). `MACBOX_REPO` overrides the repo root.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use macbox_e2b::{
    AppReadySession, CommandOptions, E2bClient, ListSandboxes, Metadata, NewSandbox, PrepareSpec,
    ProjectTag, SessionOptions, Upload,
};

const NOTES_TITLE: &str = "macbox Notes";

// Same steps as research/snapshot/scripts/snapapp.sh `launch`: Xvfb with all fds
// redirected (so the envd stream can end), boot Darling, then wait for the window.
const LAUNCH: &str = r#"set -u
export DISPLAY=:99
setsid Xvfb :99 -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb99.log 2>&1 &
for _ in $(seq 1 100); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.05; done
timeout 120 darling shell true </dev/null >/dev/null 2>&1 || { echo "darling boot failed"; exit 1; }
bash /home/user/mb/runtime/gui/run-gui-app.sh --no-fix -d :99 -t 'macbox Notes' -l /tmp/notes.log /home/user/mb/NotesApp.app </dev/null"#;

// Persistent MCP server on the app's display (bash `exec`: stdin goes straight to macbox).
// `boot` first records the external display :99 in macbox's darling state.
const MCP_CMD: &str = "export MACBOX_DARLING_DISPLAY=:99; /home/user/bin/macbox --backend darling boot </dev/null >/tmp/macbox-boot.log 2>&1; exec /home/user/bin/macbox --backend darling mcp 2>>/tmp/macbox-mcp.log";
const CLI: &str = "MACBOX_DARLING_DISPLAY=:99 /home/user/bin/macbox --backend darling";

const READY: &str =
    "DISPLAY=:99 xdotool search --onlyvisible --name 'macbox Notes' | head -1 | grep -q .";

// snapapp.sh `probe`: click the field, type the token, click "Add note", wait for the log line.
fn probe_cmd(token: &str) -> String {
    format!(
        r#"export DISPLAY=:99
wid=$(xdotool search --onlyvisible --name '{NOTES_TITLE}' | head -1)
[ -n "$wid" ] || {{ echo "PROBE_FAIL no window"; exit 2; }}
eval "$(xdotool getwindowgeometry --shell "$wid")"
xdotool mousemove $((X+190)) $((Y+118)) click 1; sleep 0.3
xdotool type --delay 30 '{token}'; sleep 0.2
xdotool mousemove $((X+412)) $((Y+118)) click 1
for _ in $(seq 1 200); do grep -q '^ADD {token}$' /tmp/notes.log && break; sleep 0.05; done
grep -q '^ADD {token}$' /tmp/notes.log && echo PROBE_OK || echo PROBE_FAIL
echo "ADD_LINES_IN_LOG=$(grep -c '^ADD ' /tmp/notes.log)""#
    )
}

struct Args {
    smoke: bool,
    sweep: Option<String>,
    template: String,
    tag: Option<String>,
    restores: usize,
    json: Option<PathBuf>,
    macbox_bin: Option<PathBuf>,
    bench_n: usize,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        smoke: false,
        sweep: None,
        template: "macbox-darling-6g".into(),
        tag: None,
        restores: 3,
        json: None,
        macbox_bin: std::env::var_os("MACBOX_LINUX_BIN").map(PathBuf::from),
        bench_n: 20,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        let mut val = |n: &str| it.next().ok_or(format!("{n} needs a value"));
        match x.as_str() {
            "--smoke" => a.smoke = true,
            "--stdin-probe" => {}
            "--sweep" => a.sweep = Some(val("--sweep")?),
            "--template" => a.template = val("--template")?,
            "--tag" => a.tag = Some(val("--tag")?),
            "--restores" => {
                a.restores = val("--restores")?
                    .parse()
                    .map_err(|e| format!("--restores: {e}"))?
            }
            "--json" => a.json = Some(PathBuf::from(val("--json")?)),
            "--macbox-bin" => a.macbox_bin = Some(PathBuf::from(val("--macbox-bin")?)),
            "--bench" => {
                a.bench_n = val("--bench")?
                    .parse()
                    .map_err(|e| format!("--bench: {e}"))?
            }
            "-h" | "--help" => return Err("see the header of examples/e2b_snapshot.rs".into()),
            o => return Err(format!("unknown argument {o}")),
        }
    }
    Ok(a)
}

fn repo_root() -> PathBuf {
    std::env::var_os("MACBOX_REPO")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

type BoxErr = Box<dyn std::error::Error>;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "macbox_e2b=info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let client = match E2bClient::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let res = if let Some(t) = &args.sweep {
        sweep(&client, t).await
    } else if std::env::args().any(|a| a == "--stdin-probe") {
        stdin_probe(&client, &args).await
    } else if args.smoke {
        smoke(&client, &args).await
    } else {
        full(&client, &args).await
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("FAILED: {e}");
            ExitCode::FAILURE
        }
    }
}

fn tag_from(args: &Args) -> Result<ProjectTag, BoxErr> {
    let t = args
        .tag
        .clone()
        .unwrap_or_else(|| format!("e2e{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    Ok(ProjectTag::new(&t)?)
}

async fn sweep(client: &E2bClient, tag: &str) -> Result<(), BoxErr> {
    let tag = ProjectTag::new(tag)?;
    let r = AppReadySession::cleanup(client, &tag, Duration::ZERO).await?;
    println!("{}", serde_json::to_string_pretty(&r)?);
    Ok(())
}

/// One sandbox from the template: command with stdout/stderr/exit code, file
/// write/read, list by metadata, kill.
async fn smoke(client: &E2bClient, args: &Args) -> Result<(), BoxErr> {
    let tag = tag_from(args)?;
    let mut md = Metadata::new();
    md.insert("macbox-tag".into(), tag.to_string());
    let t0 = Instant::now();
    let sb = client
        .create_sandbox(
            &NewSandbox::new(&args.template, Duration::from_secs(300)).with_metadata(md.clone()),
        )
        .await?;
    println!(
        "create {} ms (envd {})",
        t0.elapsed().as_millis(),
        sb.envd_version
    );
    let envd = client.envd(&sb);
    let out = async {
        let t = Instant::now();
        let o = envd
            .run(
                "echo out; echo err >&2; whoami; exit 3",
                &CommandOptions::default(),
            )
            .await?;
        println!(
            "run {} ms: exit={} stdout={:?} stderr={:?}",
            t.elapsed().as_millis(),
            o.exit_code,
            o.stdout,
            o.stderr
        );
        assert_eq!(o.exit_code, 3);
        assert_eq!(o.stdout, "out\nuser\n");
        assert_eq!(o.stderr, "err\n");
        let data: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();
        envd.write_file("/tmp/smoke/bin.dat", &data, None).await?;
        let back = envd.read_file("/tmp/smoke/bin.dat", None).await?;
        assert_eq!(back, data, "binary round trip");
        let o = envd
            .run_ok(
                "sha256sum /tmp/smoke/bin.dat | cut -c1-16",
                &CommandOptions::default(),
            )
            .await?;
        println!(
            "file round trip ok ({} bytes, sha {})",
            back.len(),
            o.stdout.trim()
        );
        let listed = client
            .list_sandboxes(&ListSandboxes {
                metadata: md.clone(),
                ..Default::default()
            })
            .await?;
        println!("list by tag: {} sandbox(es)", listed.len());
        assert!(listed.iter().any(|s| s.sandbox_id == sb.sandbox_id));
        // pause -> connect (resume) -> command, then fork x1.
        let t = Instant::now();
        let paused = client.pause_sandbox(&sb.sandbox_id).await?;
        let pause_ms = t.elapsed().as_millis();
        let again = client.pause_sandbox(&sb.sandbox_id).await?;
        let t = Instant::now();
        let resumed = client.connect_sandbox(&sb.sandbox_id, Some(Duration::from_secs(300))).await?;
        let connect_ms = t.elapsed().as_millis();
        let o = client.envd(&resumed).run_ok("cat /tmp/smoke/bin.dat | wc -c", &CommandOptions::default()).await?;
        println!(
            "pause {paused} ({pause_ms} ms), pause again {again}, connect {connect_ms} ms, file after resume: {} bytes",
            o.stdout.trim()
        );
        assert!(paused && !again);
        let t = Instant::now();
        let forks = client.fork_sandbox(&sb.sandbox_id, 1, Some(Duration::from_secs(120))).await?;
        let fork_ms = t.elapsed().as_millis();
        for f in forks {
            let f = f.map_err(|e| format!("fork failed: {}", e.message))?;
            let o = client.envd(&f).run_ok("wc -c < /tmp/smoke/bin.dat", &CommandOptions::default()).await?;
            println!("fork {} ms -> sandbox with file {} bytes; killed {}", fork_ms, o.stdout.trim(), client.kill_sandbox(&f.sandbox_id).await?);
        }
        client
            .set_timeout(&sb.sandbox_id, Duration::from_secs(240))
            .await?;
        Ok::<(), BoxErr>(())
    }
    .await;
    let killed = client.kill_sandbox(&sb.sandbox_id).await?;
    println!(
        "kill -> {killed}; second kill -> {}",
        client.kill_sandbox(&sb.sandbox_id).await?
    );
    out
}

#[derive(serde::Serialize)]
struct ProbeResult {
    token: String,
    ok: bool,
    add_lines: u32,
    probe_ms: u128,
}

async fn full(client: &E2bClient, args: &Args) -> Result<(), BoxErr> {
    let tag = tag_from(args)?;
    eprintln!("tag: {tag}");
    let repo = repo_root();
    let mb = "/home/user/mb";
    let mut spec = PrepareSpec::new(&args.template, None, LAUNCH);
    spec.app_name = Some("NotesApp.app".into());
    spec.uploads = vec![
        Upload::new(
            repo.join("runtime/scripts"),
            format!("{mb}/runtime/scripts"),
        ),
        Upload::new(repo.join("runtime/sdk"), format!("{mb}/runtime/sdk")).skip("screenshots"),
        Upload::new(repo.join("runtime/gui"), format!("{mb}/runtime/gui")).skip("screenshots"),
        Upload::new(
            repo.join("examples/darling-notes/NotesApp.m"),
            format!("{mb}/NotesApp.m"),
        ),
    ];
    spec.setup = vec![
        "bash /home/user/mb/runtime/gui/setup-sandbox.sh >/tmp/setup.log 2>&1 </dev/null; rc=$?; tail -3 /tmp/setup.log; exit $rc".into(),
        "cd /home/user/mb && runtime/scripts/mac-cc -fobjc-arc -framework AppKit -framework Foundation -o NotesApp NotesApp.m && runtime/scripts/mac-bundle NotesApp dev.macbox.notes NotesApp.app 'macbox Notes' && ls NotesApp.app/Contents/MacOS".into(),
    ];
    spec.ready_cmd = Some(READY.into());
    let mut opts = SessionOptions::new(tag.clone());
    opts.sandbox_ttl = Duration::from_secs(20 * 60);
    // Persistent MCP channel: needs a Linux `macbox` build (x86_64) to upload.
    match &args.macbox_bin {
        Some(bin) => {
            spec.uploads.push(Upload::new(bin, "/home/user/bin/macbox"));
            opts.mcp_cmd = Some(MCP_CMD.into());
            opts.mcp_required = true;
        }
        None => {
            eprintln!("no --macbox-bin / MACBOX_LINUX_BIN: running without the MCP channel");
            opts.mcp_cmd = None;
        }
    }

    let t_prep = Instant::now();
    let prepared = AppReadySession::prepare(client.clone(), opts, spec).await;
    let (mut s, prep) = match prepared {
        Ok(x) => x,
        Err(e) => {
            let _ = AppReadySession::cleanup(client, &tag, Duration::ZERO).await;
            return Err(e.into());
        }
    };
    eprintln!(
        "prepared in {} ms (sandbox {}): {}",
        t_prep.elapsed().as_millis(),
        prep.sandbox_id,
        prep.launch_output_tail.trim()
    );

    let mut flow = run_flow(&mut s, args.restores, &tag).await;
    let mut bench = serde_json::Value::Null;
    if flow.is_ok() && s.mcp().is_some() && args.bench_n > 0 {
        match bench_channel(&mut s, args.bench_n, 2).await {
            Ok(b) => bench = b,
            Err(e) => flow = Err(format!("channel bench: {e}").into()),
        }
    }

    // A fresh-process restore re-attaches to the checkpointed `macbox mcp` by its pid.
    let mut fresh = serde_json::Value::Null;
    if flow.is_ok() && s.mcp().is_some() {
        let mut o2 = SessionOptions::new(tag.clone());
        o2.mcp_cmd = Some(MCP_CMD.into());
        o2.sandbox_ttl = Duration::from_secs(600);
        match AppReadySession::from_checkpoint(client.clone(), o2, "ready", Some(READY.into()))
            .await
        {
            Ok((mut s2, r)) => {
                let st = s2.tool("status", serde_json::json!({})).await;
                eprintln!(
                    "from_checkpoint: reattached={:?} in {:?} ms, status call ok={}",
                    r.mcp_reattached,
                    r.mcp_reattach_ms,
                    st.as_ref().map(|t| !t.is_error).unwrap_or(false)
                );
                if r.mcp_reattached != Some(true) || st.is_err() {
                    flow = Err(
                        format!("from_checkpoint MCP: {:?} / {:?}", r.mcp_error, st.err()).into(),
                    );
                }
                fresh = serde_json::to_value(&r).unwrap_or_default();
                let _ = s2.close(false).await;
            }
            Err(e) => flow = Err(format!("from_checkpoint: {e}").into()),
        }
    }

    // Cleanup on every path: this session's sandbox + snapshots, then the whole tag.
    let closed = s.close(true).await;
    let swept = AppReadySession::cleanup(client, &tag, Duration::ZERO).await;
    let mut md = Metadata::new();
    md.insert("macbox-tag".into(), tag.to_string());
    let left_sb = client
        .list_sandboxes(&ListSandboxes {
            metadata: md,
            states: vec!["running".into(), "paused".into()],
            limit: None,
        })
        .await
        .map(|v| v.len());
    let left_snap = AppReadySession::find_checkpoint(client, &tag, "ready")
        .await
        .is_ok();

    let (checkpoint, restores, probes) = flow?;
    let report = serde_json::json!({
        "template": args.template,
        "prepare": prep,
        "checkpoint": checkpoint,
        "restores": restores,
        "probes": probes,
        "channel_bench": bench,
        "from_checkpoint": fresh,
        "cleanup": { "close": closed, "sweep": swept.as_ref().map_err(|e| e.to_string()).ok(),
                     "sandboxes_left": left_sb.as_ref().ok(), "snapshot_left": left_snap },
    });
    let text = serde_json::to_string_pretty(&report)?;
    println!("{text}");
    if let Some(p) = &args.json {
        std::fs::write(p, &text)?;
    }
    if left_snap || left_sb.map(|n| n > 0).unwrap_or(true) {
        return Err("resources left behind after cleanup".into());
    }
    Ok(())
}

type FlowOut = (
    macbox_e2b::Checkpoint,
    Vec<macbox_e2b::RestoreReport>,
    Vec<ProbeResult>,
);

async fn run_flow(s: &mut AppReadySession, n: usize, tag: &ProjectTag) -> Result<FlowOut, BoxErr> {
    let cp = s.checkpoint("ready").await?;
    eprintln!("checkpoint {} in {:?} ms", cp.snapshot_name, cp.snapshot_ms);
    let mut restores = Vec::new();
    let mut probes = Vec::new();
    for i in 0..n {
        let r = if i == 0 {
            s.restore("ready").await?
        } else {
            s.rollback().await?
        };
        eprintln!(
            "restore {i}: create {} ms, first command {} ms, verified {:?} total {} ms",
            r.create_ms, r.first_command_ms, r.verified, r.total_ms
        );
        let token = format!("r{i}{tag}");
        let tp = Instant::now();
        let o = s.run(&probe_cmd(&token), Duration::from_secs(60)).await?;
        let add_lines = o
            .stdout
            .lines()
            .find_map(|l| l.strip_prefix("ADD_LINES_IN_LOG="))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        let p = ProbeResult {
            ok: o.stdout.contains("PROBE_OK"),
            token,
            add_lines,
            probe_ms: tp.elapsed().as_millis(),
        };
        eprintln!(
            "probe {i}: ok={} add_lines={} {} ms",
            p.ok, p.add_lines, p.probe_ms
        );
        if !p.ok || p.add_lines != 1 {
            restores.push(r);
            probes.push(p);
            return Err(format!("probe {i} failed: {}", o.tail(800)).into());
        }
        restores.push(r);
        probes.push(p);
    }
    Ok((cp, restores, probes))
}

fn stats(mut v: Vec<f64>) -> serde_json::Value {
    if v.is_empty() {
        return serde_json::Value::Null;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = v.len();
    let med = if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    };
    let p95 = v[((0.95 * n as f64).ceil() as usize).clamp(1, n) - 1];
    let r = |x: f64| (x * 10.0).round() / 10.0;
    serde_json::json!({"n": n, "median_ms": r(med), "p95_ms": r(p95), "min_ms": r(v[0]), "max_ms": r(v[n - 1])})
}

/// Per-call latency on the client: the persistent MCP channel vs one `commands.run`
/// per action. Runs on the current (restored) sandbox.
async fn bench_channel(
    s: &mut AppReadySession,
    n: usize,
    warm: usize,
) -> Result<serde_json::Value, BoxErr> {
    use serde_json::json;
    let listed = s.mcp().unwrap().request("tools/list", json!({})).await?;
    let tools: Vec<String> = listed["tools"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| t["name"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    eprintln!("MCP tools: {}", tools.join(","));
    let mut out = serde_json::Map::new();

    let mut pings = Vec::new();
    for i in 0..warm + n {
        let t = Instant::now();
        s.mcp().unwrap().request("ping", json!({})).await?;
        if i >= warm {
            pings.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    out.insert("mcp_ping".into(), stats(pings));

    // Pipelining: 5 requests in flight at once over the one channel.
    let mut burst = Vec::new();
    for i in 0..warm + n {
        let m = s.mcp().unwrap();
        let t = Instant::now();
        let rs = futures_util::future::join_all((0..5).map(|_| m.request("ping", json!({})))).await;
        for r in rs {
            r?;
        }
        if i >= warm {
            burst.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    out.insert("mcp_ping_x5_concurrent".into(), stats(burst));

    let ops = [
        ("status", json!({})),
        ("screenshot", json!({})),
        ("tap", json!({"x": 1100, "y": 100})),
        ("ui_tree", json!({})),
        ("type_text", json!({"text": "x"})),
        ("observe", json!({"only_interactive": true})),
        ("act", json!({"steps": [{"tap": {"x": 1100, "y": 100}}]})),
    ];
    for (name, args) in ops {
        if !tools.iter().any(|t| t == name) {
            out.insert(format!("mcp_{name}"), json!({"skipped": "tool not listed"}));
            continue;
        }
        let (mut v, mut errs, mut bytes, mut first_err) = (Vec::new(), 0, Vec::new(), None);
        for i in 0..warm + n {
            let t = Instant::now();
            let r = match s.tool(name, args.clone()).await {
                Ok(r) => r,
                Err(e) => {
                    // Is the channel itself still working (ping), or is this one call stuck?
                    let ping = match s.mcp() {
                        Some(m) => {
                            let t = Instant::now();
                            format!(
                                "{:?} after {} ms",
                                m.request("ping", json!({})).await.map(|_| "pong"),
                                t.elapsed().as_millis()
                            )
                        }
                        None => "no channel".into(),
                    };
                    eprintln!("after timeout, ping: {ping}");
                    // Does a raw stdin write reach the server? Compare its read counters.
                    let io = "p=$(pgrep -f 'darling mcp' | head -1); tr '\\n' ' ' < /proc/$p/io";
                    let before = s
                        .run(io, Duration::from_secs(20))
                        .await
                        .map(|o| o.stdout)
                        .unwrap_or_default();
                    if let Some(m) = s.mcp() {
                        let line = b"{\"jsonrpc\":\"2.0\",\"id\":999999,\"method\":\"ping\"}\n";
                        let sent = s.envd().send_stdin(m.pid(), line).await;
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        let after = s
                            .run(io, Duration::from_secs(20))
                            .await
                            .map(|o| o.stdout)
                            .unwrap_or_default();
                        eprintln!("raw stdin write ({} bytes): {sent:?}\n  io before: {before}\n  io after:  {after}", line.len());
                    }
                    let diag = s
                        .run(
                            "ps -eo pid,ppid,etimes,stat,args | grep -E 'macbox|import|xwd|xdotool|convert' | grep -v grep; p=$(pgrep -f 'macbox --backend darling mcp' | head -1); for t in /proc/$p/task/*; do echo \"$(basename $t) $(cat $t/wchan) $(cat $t/stat | cut -d' ' -f3)\"; done; ls -l /proc/$p/fd | head -20; echo ---; tail -20 /tmp/macbox-mcp.log",
                            Duration::from_secs(30),
                        )
                        .await
                        .map(|o| o.combined())
                        .unwrap_or_default();
                    return Err(format!(
                        "{name} call {i}: {e}\n--- in-sandbox diagnostics ---\n{diag}"
                    )
                    .into());
                }
            };
            let dt = t.elapsed().as_secs_f64() * 1000.0;
            if r.is_error {
                errs += 1;
                first_err.get_or_insert_with(|| r.text().chars().take(200).collect::<String>());
            }
            if i >= warm {
                v.push(dt);
                bytes.push(r.response_bytes as f64);
            }
        }
        let mut st = stats(v);
        st["tool_errors"] = errs.into();
        st["response_bytes_median"] = stats(bytes)["median_ms"].clone();
        if let Some(e) = first_err {
            st["first_error"] = e.into();
        }
        eprintln!("mcp {name}: {st}");
        out.insert(format!("mcp_{name}"), st);
    }

    // Same calls with stdin over one StreamInput request instead of SendInput per call.
    s.mcp_mut().unwrap().use_stream_input(true).await?;
    for (key, name, args) in [
        ("mcp_stream_ping", "", json!({})),
        ("mcp_stream_tap", "tap", json!({"x": 1100, "y": 100})),
        ("mcp_stream_screenshot", "screenshot", json!({})),
    ] {
        let mut v = Vec::new();
        for i in 0..warm + n {
            let t = Instant::now();
            if name.is_empty() {
                s.mcp().unwrap().request("ping", json!({})).await?;
            } else {
                let r = s.tool(name, args.clone()).await?;
                if r.is_error {
                    return Err(format!("{key}: {}", r.text()).into());
                }
            }
            if i >= warm {
                v.push(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let st = stats(v);
        eprintln!("{key}: {st}");
        out.insert(key.into(), st);
    }
    let mut burst = Vec::new();
    for i in 0..warm + n {
        let m = s.mcp().unwrap();
        let t = Instant::now();
        let rs = futures_util::future::join_all((0..5).map(|_| m.request("ping", json!({})))).await;
        for r in rs {
            r?;
        }
        if i >= warm {
            burst.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    eprintln!("mcp_stream_ping_x5_concurrent: {}", stats(burst.clone()));
    out.insert("mcp_stream_ping_x5_concurrent".into(), stats(burst));
    s.mcp_mut().unwrap().use_stream_input(false).await?;

    let runs = [
        ("run_true", "true".to_string()),
        (
            "run_xdotool_tap",
            "DISPLAY=:99 xdotool mousemove 1100 100 click 1".to_string(),
        ),
        ("run_cli_tap", format!("{CLI} tap 1100 100")),
        (
            "run_cli_screenshot",
            format!("{CLI} screenshot -o /tmp/bench-shot.png"),
        ),
    ];
    for (key, cmd) in runs {
        let (mut v, mut fails) = (Vec::new(), 0);
        for i in 0..warm + n {
            let t = Instant::now();
            let o = s.run(&cmd, Duration::from_secs(60)).await?;
            if o.exit_code != 0 {
                fails += 1;
            }
            if i >= warm {
                v.push(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let mut st = stats(v);
        st["nonzero_exits"] = fails.into();
        eprintln!("{key}: {st}");
        out.insert(key.into(), st);
    }
    Ok(serde_json::Value::Object(out))
}

/// Does stdin reach a process over `SendInput` and over one `StreamInput` request?
async fn stdin_probe(client: &E2bClient, args: &Args) -> Result<(), BoxErr> {
    let tag = tag_from(args)?;
    let mut md = Metadata::new();
    md.insert("macbox-tag".into(), tag.to_string());
    let sb = client
        .create_sandbox(
            &NewSandbox::new(&args.template, Duration::from_secs(180)).with_metadata(md),
        )
        .await?;
    let envd = client.envd(&sb);
    let res = async {
        envd.wait_ready(Duration::from_secs(30)).await?;
        let mut p = envd
            .spawn("exec cat", &CommandOptions::default(), true)
            .await?;
        let t = Instant::now();
        envd.send_stdin(p.pid, b"unary\n").await?;
        let sent = t.elapsed();
        println!(
            "SendInput: request {} ms, echo after {:?}",
            sent.as_millis(),
            wait_echo(&mut p.events, "unary").await
        );
        let si = envd.stream_stdin(p.pid).await?;
        for i in 0..5 {
            let t = Instant::now();
            si.send(format!("stream{i}\n").as_bytes())?;
            let want: &'static str = ["stream0", "stream1", "stream2", "stream3", "stream4"][i];
            println!(
                "StreamInput #{i}: echo after {:?} (open={})",
                wait_echo(&mut p.events, want).await.map(|d| d.as_millis()),
                si.is_open()
            );
            let _ = t;
        }
        let closed = tokio::time::timeout(Duration::from_secs(10), si.close()).await;
        println!("StreamInput close: {closed:?}");
        Ok::<(), BoxErr>(())
    }
    .await;
    client.kill_sandbox(&sb.sandbox_id).await?;
    res
}

async fn wait_echo(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<macbox_e2b::ProcessEvent>,
    want: &str,
) -> Option<Duration> {
    let t = Instant::now();
    let mut got = Vec::new();
    while t.elapsed() < Duration::from_secs(8) {
        match tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
            Ok(Some(macbox_e2b::ProcessEvent::Stdout(b))) => {
                got.extend(b);
                if String::from_utf8_lossy(&got).contains(want) {
                    return Some(t.elapsed());
                }
            }
            Ok(Some(e)) => eprintln!("event {e:?}"),
            Ok(None) => return None,
            Err(_) => {}
        }
    }
    None
}
