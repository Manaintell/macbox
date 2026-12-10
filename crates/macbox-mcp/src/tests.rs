//! Handler tests against [`FakeBackend`] plus an end-to-end MCP round trip over a duplex pipe.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use macbox_core::{ImageFormat, LogLine, MacboxConfig, Platform, Point, Screenshot};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::args::*;
use crate::fake::{png_bytes, Call, FakeBackend};
use crate::MacboxServer;

fn server_with(fake: FakeBackend) -> (MacboxServer, Arc<FakeBackend>) {
    let fake = Arc::new(fake);
    (
        MacboxServer::new(MacboxConfig::default(), fake.clone()),
        fake,
    )
}

fn server() -> (MacboxServer, Arc<FakeBackend>) {
    server_with(FakeBackend::new())
}

fn to_json(r: &CallToolResult) -> Value {
    serde_json::to_value(r).expect("CallToolResult serializes")
}

/// All text blocks joined by newlines.
fn text(r: &CallToolResult) -> String {
    to_json(r)["content"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| c["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn is_error(r: &CallToolResult) -> bool {
    r.is_error == Some(true)
}

fn ok(r: std::result::Result<CallToolResult, rmcp::ErrorData>) -> CallToolResult {
    r.expect("tool errors must be CallToolResult, never protocol errors")
}

#[tokio::test]
async fn screenshot_returns_png_image_and_dimensions() {
    let (s, fake) = server();
    let r = ok(s.screenshot(Parameters(ScreenshotArgs::default())).await);
    assert!(!is_error(&r));
    let v = to_json(&r);
    let content = v["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[0]["mimeType"], "image/png");
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(content[0]["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(decoded, png_bytes());
    assert_eq!(content[1]["type"], "text");
    assert!(text(&r).contains("1170x2532 px"), "{}", text(&r));
    assert_eq!(fake.calls(), vec![Call::Screenshot]);
}

#[tokio::test]
async fn screenshot_uses_jpeg_mime_and_handles_unknown_size() {
    let shot = Screenshot {
        data: vec![0xFF, 0xD8, 0xFF, 0xE0],
        format: ImageFormat::Jpeg,
        width: 0,
        height: 0,
    };
    let (s, _) = server_with(FakeBackend {
        shot: Some(shot),
        ..FakeBackend::new()
    });
    let r = ok(s.screenshot(Parameters(ScreenshotArgs::default())).await);
    assert_eq!(to_json(&r)["content"][0]["mimeType"], "image/jpeg");
    assert!(text(&r).contains("unknown size"));

    let empty = Screenshot {
        data: vec![],
        format: ImageFormat::Png,
        width: 0,
        height: 0,
    };
    let (s, _) = server_with(FakeBackend {
        shot: Some(empty),
        ..FakeBackend::new()
    });
    assert!(is_error(&ok(s
        .screenshot(Parameters(ScreenshotArgs::default()))
        .await)));
}

#[tokio::test]
async fn tap_validates_and_forwards_points() {
    let (s, fake) = server();
    let r = ok(s.tap(Parameters(TapArgs { x: 10.5, y: 20.0 })).await);
    assert!(!is_error(&r));
    assert_eq!(fake.calls(), vec![Call::Tap(Point { x: 10.5, y: 20.0 })]);

    let r = ok(s.tap(Parameters(TapArgs { x: -1.0, y: 0.0 })).await);
    assert!(is_error(&r));
    assert!(text(&r).contains("non-negative"));
    assert_eq!(
        fake.calls().len(),
        1,
        "invalid tap must not reach the backend"
    );
}

#[tokio::test]
async fn tap_element_taps_center_exact_and_fuzzy() {
    let (s, fake) = server();
    let r = ok(s
        .tap_element(Parameters(TapElementArgs {
            text: "Log In".into(),
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("(70, 120)"));
    let r = ok(s
        .tap_element(Parameters(TapElementArgs {
            text: "sign up".into(),
        }))
        .await);
    assert!(!is_error(&r));
    assert_eq!(
        fake.calls(),
        vec![
            Call::UiTree,
            Call::Tap(Point { x: 70.0, y: 120.0 }),
            Call::UiTree,
            Call::Tap(Point { x: 70.0, y: 220.0 })
        ]
    );
}

#[tokio::test]
async fn tap_element_missing_lists_candidates() {
    let (s, fake) = server();
    let r = ok(s
        .tap_element(Parameters(TapElementArgs {
            text: "Checkout".into(),
        }))
        .await);
    assert!(is_error(&r));
    let t = text(&r);
    assert!(t.contains("Log In | Sign Up"), "{t}");
    assert!(t.contains("`ui_tree`"), "{t}");
    assert_eq!(fake.calls(), vec![Call::UiTree]);
    assert!(is_error(&ok(s
        .tap_element(Parameters(TapElementArgs { text: " ".into() }))
        .await)));
}

#[tokio::test]
async fn swipe_defaults_and_validation() {
    let (s, fake) = server();
    let args = SwipeArgs {
        from_x: 200.0,
        from_y: 700.0,
        to_x: 200.0,
        to_y: 200.0,
        duration: None,
    };
    assert!(!is_error(&ok(s.swipe(Parameters(args.clone())).await)));
    match &fake.calls()[0] {
        Call::Swipe(sw) => {
            assert_eq!(sw.duration, crate::DEFAULT_SWIPE_SECONDS);
            assert_eq!(sw.from, Point { x: 200.0, y: 700.0 });
            assert_eq!(sw.to, Point { x: 200.0, y: 200.0 });
        }
        other => panic!("unexpected call {other:?}"),
    }
    let bad = SwipeArgs {
        duration: Some(0.0),
        ..args
    };
    assert!(is_error(&ok(s.swipe(Parameters(bad)).await)));
    assert_eq!(fake.calls().len(), 1);
}

#[tokio::test]
async fn simple_device_tools_forward() {
    let (s, fake) = server();
    assert!(!is_error(&ok(s
        .type_text(Parameters(TypeTextArgs {
            text: "héllo".into(),
            element: None,
        }))
        .await)));
    assert!(!is_error(&ok(s
        .press_button(Parameters(PressButtonArgs {
            name: "home".into()
        }))
        .await)));
    assert!(!is_error(&ok(s
        .launch(Parameters(BundleArgs {
            bundle_id: " com.x.y ".into()
        }))
        .await)));
    assert!(!is_error(&ok(s
        .terminate(Parameters(BundleArgs {
            bundle_id: "com.x.y".into()
        }))
        .await)));
    assert!(!is_error(&ok(s.boot().await)));
    let st = ok(s.status().await);
    assert!(text(&st).contains("\"ready\": true"));
    assert!(!is_error(&ok(s.shutdown().await)));
    assert_eq!(
        fake.calls(),
        vec![
            Call::Type("héllo".into()),
            Call::Button("home".into()),
            Call::Launch("com.x.y".into()),
            Call::Terminate("com.x.y".into()),
            Call::Boot,
            Call::Status,
            Call::Status,
            Call::Shutdown,
        ]
    );
    // Empty inputs are rejected before reaching the backend.
    assert!(is_error(&ok(s
        .type_text(Parameters(TypeTextArgs {
            text: String::new(),
            element: None,
        }))
        .await)));
    assert!(is_error(&ok(s
        .launch(Parameters(BundleArgs {
            bundle_id: "".into()
        }))
        .await)));
    assert!(is_error(&ok(s
        .press_button(Parameters(PressButtonArgs { name: " ".into() }))
        .await)));
    assert_eq!(fake.calls().len(), 8);
}

#[tokio::test]
async fn ui_tree_is_pruned_json() {
    let (s, _) = server();
    let r = ok(s
        .ui_tree(Parameters(UiTreeArgs {
            max_depth: None,
            raw: None,
        }))
        .await);
    let t = text(&r);
    let (header, body) = t.split_once('\n').unwrap();
    assert!(header.contains("3 of 3 nodes"), "{header}");
    let v: Value = serde_json::from_str(body).unwrap();
    assert_eq!(v["children"][0]["center"], json!([70.0, 120.0]));

    let r = ok(s
        .ui_tree(Parameters(UiTreeArgs {
            max_depth: Some(0),
            raw: None,
        }))
        .await);
    assert!(text(&r).contains("2 nodes below depth 0 truncated"));
}

#[tokio::test]
async fn logs_query_and_limit() {
    let lines = (0..5)
        .map(|i| LogLine {
            timestamp: None,
            level: None,
            process: Some("Demo".into()),
            message: format!("m{i}"),
        })
        .collect();
    let (s, fake) = server_with(FakeBackend {
        logs: lines,
        ..FakeBackend::new()
    });
    let r = ok(s
        .logs(Parameters(LogsArgs {
            process: Some("Demo".into()),
            seconds: Some(120.0),
            limit: Some(2),
        }))
        .await);
    let t = text(&r);
    assert!(t.starts_with("2 log lines:\nDemo: m3\nDemo: m4"), "{t}");
    match &fake.calls()[0] {
        Call::Logs(q) => {
            assert_eq!(q.process.as_deref(), Some("Demo"));
            assert_eq!(q.seconds, 60.0);
            assert_eq!(q.limit, 2);
        }
        other => panic!("unexpected {other:?}"),
    }
    let r = ok(s.logs(Parameters(LogsArgs::default())).await);
    match &fake.calls()[1] {
        Call::Logs(q) => assert_eq!((q.process.clone(), q.seconds, q.limit), (None, 5.0, 200)),
        other => panic!("unexpected {other:?}"),
    }
    assert!(text(&r).starts_with("5 log lines"));
    assert!(is_error(&ok(s
        .logs(Parameters(LogsArgs {
            seconds: Some(-1.0),
            ..Default::default()
        }))
        .await)));

    let (s, _) = server();
    assert!(text(&ok(s.logs(Parameters(LogsArgs::default())).await)).contains("No log lines"));
}

#[tokio::test]
async fn backend_errors_become_tool_errors_with_hints() {
    let (s, _) = server_with(FakeBackend::failing("agent down"));
    let results = vec![
        ok(s.boot().await),
        ok(s.status().await),
        ok(s.screenshot(Parameters(ScreenshotArgs::default())).await),
        ok(s.tap(Parameters(TapArgs { x: 1.0, y: 1.0 })).await),
        ok(
            s.tap_element(Parameters(TapElementArgs { text: "x".into() }))
                .await,
        ),
        ok(s.swipe(Parameters(SwipeArgs {
            from_x: 1.0,
            from_y: 1.0,
            to_x: 2.0,
            to_y: 2.0,
            duration: None,
        }))
        .await),
        ok(s.type_text(Parameters(TypeTextArgs {
            text: "a".into(),
            element: None,
        }))
        .await),
        ok(s.press_button(Parameters(PressButtonArgs {
            name: "home".into(),
        }))
        .await),
        ok(s.ui_tree(Parameters(UiTreeArgs::default())).await),
        ok(s.logs(Parameters(LogsArgs::default())).await),
        ok(s.launch(Parameters(BundleArgs {
            bundle_id: "a.b".into(),
        }))
        .await),
        ok(s.terminate(Parameters(BundleArgs {
            bundle_id: "a.b".into(),
        }))
        .await),
        ok(s.shutdown().await),
    ];
    for r in results {
        assert!(is_error(&r));
        let t = text(&r);
        assert!(t.contains("protocol error: agent down"), "{t}");
        assert!(t.contains("Hint: "), "{t}");
    }
}

#[tokio::test]
async fn install_infers_platform_and_bundle_id() {
    let dir = tempfile::tempdir().unwrap();
    let ipa = dir.path().join("Demo.ipa");
    std::fs::write(&ipa, b"PK").unwrap();
    let mac = dir.path().join("Mac.app");
    std::fs::create_dir_all(mac.join("Contents/MacOS")).unwrap();
    std::fs::write(
        mac.join("Contents/Info.plist"),
        "<plist><dict><key>CFBundleIdentifier</key><string>com.example.mac</string></dict></plist>",
    )
    .unwrap();

    let (s, fake) = server();
    let r = ok(s
        .install(Parameters(InstallArgs {
            path: ipa.display().to_string(),
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    let r = ok(s
        .install(Parameters(InstallArgs {
            path: mac.display().to_string(),
        }))
        .await);
    assert!(text(&r).contains("com.example.mac"));
    let calls = fake.calls();
    match (&calls[0], &calls[1]) {
        (Call::Install(a), Call::Install(b)) => {
            assert_eq!((a.platform, a.bundle_id.clone()), (Platform::Ios, None));
            assert_eq!(
                (b.platform, b.bundle_id.as_deref()),
                (Platform::Macos, Some("com.example.mac"))
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    let missing = dir.path().join("nope.app").display().to_string();
    let r = ok(s.install(Parameters(InstallArgs { path: missing })).await);
    assert!(is_error(&r) && text(&r).contains("does not exist"));
}

#[tokio::test]
async fn build_reports_detection_and_platform_errors() {
    let (s, _) = server();
    let empty = tempfile::tempdir().unwrap();
    let r = ok(s
        .build(Parameters(BuildArgs {
            project_dir: empty.path().display().to_string(),
            ..Default::default()
        }))
        .await);
    assert!(is_error(&r));
    assert!(text(&r).starts_with("build failed:"), "{}", text(&r));

    let cargo = tempfile::tempdir().unwrap();
    std::fs::write(
        cargo.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(cargo.path().join("src")).unwrap();
    std::fs::write(cargo.path().join("src/main.rs"), "fn main() {}\n").unwrap();
    let r = ok(s
        .build(Parameters(BuildArgs {
            project_dir: cargo.path().display().to_string(),
            platform: Some("ios".into()),
            ..Default::default()
        }))
        .await);
    assert!(is_error(&r));
    assert!(
        text(&r).contains("platform 'ios' requested"),
        "{}",
        text(&r)
    );

    let r = ok(s
        .build(Parameters(BuildArgs {
            project_dir: cargo.path().display().to_string(),
            kind: Some("android".into()),
            ..Default::default()
        }))
        .await);
    assert!(is_error(&r) && text(&r).contains("unknown project kind"));

    let r = ok(s
        .build(Parameters(BuildArgs {
            project_dir: "/definitely/not/here".into(),
            ..Default::default()
        }))
        .await);
    assert!(is_error(&r) && text(&r).contains("not a directory"));
}

#[tokio::test]
async fn doctor_runs_real_checks() {
    let (s, _) = server();
    let r = ok(s.doctor().await);
    assert!(!is_error(&r), "{}", text(&r));
    let t = text(&r);
    assert!(t.contains("toolchain checks passed"), "{t}");
    assert!(t.contains("\"device\""), "{t}");
}

// ------------------------------------------------------------------ end-to-end over MCP

struct Client {
    reader: tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
    writer: tokio::io::WriteHalf<tokio::io::DuplexStream>,
}

impl Client {
    async fn send(&mut self, msg: Value) {
        let mut line = serde_json::to_vec(&msg).unwrap();
        line.push(b'\n');
        tokio::time::timeout(Duration::from_secs(5), self.writer.write_all(&line))
            .await
            .unwrap()
            .unwrap();
    }

    /// Read messages until the response with `id` arrives (skipping notifications).
    async fn response(&mut self, id: u64) -> Value {
        loop {
            let line = tokio::time::timeout(Duration::from_secs(10), self.reader.next_line())
                .await
                .expect("timed out waiting for server")
                .unwrap()
                .expect("server closed the stream");
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == json!(id) {
                return v;
            }
        }
    }

    async fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await;
        self.response(id).await
    }
}

#[tokio::test]
async fn mcp_round_trip_over_duplex() {
    let (s, fake) = server();
    let (client_io, server_io) = tokio::io::duplex(1 << 20);
    let (sr, sw) = tokio::io::split(server_io);
    let task = tokio::spawn(crate::serve_io(s, sr, sw));
    let (cr, cw) = tokio::io::split(client_io);
    let mut c = Client {
        reader: BufReader::new(cr).lines(),
        writer: cw,
    };

    let init = c
        .request(
            1,
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "macbox-test", "version": "0" }
            }),
        )
        .await;
    assert_eq!(init["result"]["serverInfo"]["name"], "macbox", "{init}");
    assert_eq!(
        init["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(init["result"]["instructions"]
        .as_str()
        .unwrap()
        .contains("ui_tree"));
    c.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
        .await;

    let list = c.request(2, "tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            "act",
            "boot",
            "build",
            "doctor",
            "install",
            "launch",
            "logs",
            "observe",
            "press_button",
            "screenshot",
            "shutdown",
            "status",
            "swipe",
            "tap",
            "tap_element",
            "terminate",
            "type_text",
            "ui_tree",
            "wait_for"
        ]
    );
    for t in tools {
        assert!(
            t["description"].as_str().is_some_and(|d| d.len() > 30),
            "{t}"
        );
        assert_eq!(t["inputSchema"]["type"], "object", "{t}");
    }
    let tap = tools.iter().find(|t| t["name"] == "tap").unwrap();
    let req = tap["inputSchema"]["required"].as_array().unwrap();
    assert!(
        req.contains(&json!("x")) && req.contains(&json!("y")),
        "{tap}"
    );
    assert!(tap["inputSchema"]["properties"]["x"]["description"]
        .as_str()
        .unwrap()
        .contains("points"));

    let shot = c
        .request(
            3,
            "tools/call",
            json!({ "name": "screenshot", "arguments": {} }),
        )
        .await;
    let content = shot["result"]["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "image", "{shot}");
    assert_eq!(content[0]["mimeType"], "image/png");
    assert!(!content[0]["data"].as_str().unwrap().is_empty());
    assert_eq!(content[1]["type"], "text");
    assert_ne!(shot["result"]["isError"], true);

    let tap = c
        .request(
            4,
            "tools/call",
            json!({ "name": "tap_element", "arguments": { "text": "Nope" } }),
        )
        .await;
    assert_eq!(tap["result"]["isError"], true, "{tap}");
    assert!(tap["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Hint:"));

    let tap = c
        .request(
            5,
            "tools/call",
            json!({ "name": "tap", "arguments": { "x": 5, "y": 6 } }),
        )
        .await;
    assert_ne!(tap["result"]["isError"], true, "{tap}");
    assert!(fake.calls().contains(&Call::Tap(Point { x: 5.0, y: 6.0 })));

    // Bad argument types are an isError result (rmcp's deserialize error); the
    // INSTRUCTIONS describe exactly this instead of promising a Hint line.
    let bad = c
        .request(
            6,
            "tools/call",
            json!({ "name": "tap", "arguments": { "x": "a", "y": 6 } }),
        )
        .await;
    let text = bad["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert_eq!(bad["result"]["isError"], true, "{bad}");
    assert!(text.contains("deserialize"), "{bad}");
    assert!(crate::server::INSTRUCTIONS.contains("failed to deserialize parameters"));

    // Closing the client side ends the session cleanly.
    drop(c);
    let res = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("server did not stop")
        .unwrap();
    assert!(res.is_ok(), "{res:?}");
}

#[tokio::test]
async fn build_electron_platform_rules() {
    let (s, _) = server();
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("package.json"),
        r#"{"name":"demo","devDependencies":{"electron":"^38.0.0"}}"#,
    )
    .unwrap();
    // iOS is not an Electron platform: refused before electron-builder runs.
    let r = ok(s
        .build(Parameters(BuildArgs {
            project_dir: d.path().display().to_string(),
            platform: Some("ios".into()),
            ..Default::default()
        }))
        .await);
    assert!(is_error(&r));
    assert!(
        text(&r).contains("electron project, which builds for linux or macos"),
        "{}",
        text(&r)
    );
    // macOS is accepted; the build then fails because electron-builder is not installed.
    let r = ok(s
        .build(Parameters(BuildArgs {
            project_dir: d.path().display().to_string(),
            platform: Some("macos".into()),
            ..Default::default()
        }))
        .await);
    assert!(is_error(&r));
    assert!(
        text(&r).contains("electron-builder is not installed"),
        "{}",
        text(&r)
    );
}

// ------------------------------------------------------------------ element actions

fn fake_with_field() -> FakeBackend {
    let mut f = FakeBackend::new().with_element_actions();
    f.tree.children.push(macbox_core::UiNode {
        role: "TextField".into(),
        label: Some("Email".into()),
        identifier: Some("email".into()),
        frame: macbox_core::Rect {
            x: 20.0,
            y: 300.0,
            width: 200.0,
            height: 30.0,
        },
        enabled: true,
        visible: true,
        ..Default::default()
    });
    f
}

fn press_of(label: &str, role: &str) -> Call {
    Call::Press(macbox_core::ElementTarget::label(label).with_role(role))
}

#[tokio::test]
async fn tap_element_prefers_press_element() {
    let (s, fake) = server_with(fake_with_field());
    // Fuzzy text, resolved to the exact label before pressing.
    let r = ok(s
        .tap_element(Parameters(TapElementArgs {
            text: "log in".into(),
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    assert!(
        text(&r).contains("Pressed Button \"Log In\" directly"),
        "{}",
        text(&r)
    );
    let calls = fake.calls();
    assert!(calls.contains(&press_of("Log In", "Button")), "{calls:?}");
    assert!(
        !calls.iter().any(|c| matches!(c, Call::Tap(_))),
        "{calls:?}"
    );

    // A text field is tapped (it needs keyboard focus), never pressed.
    let r = ok(s
        .tap_element(Parameters(TapElementArgs {
            text: "Email".into(),
        }))
        .await);
    assert!(text(&r).starts_with("Tapped TextField"), "{}", text(&r));
    assert!(fake
        .calls()
        .contains(&Call::Tap(Point { x: 120.0, y: 315.0 })));
}

#[tokio::test]
async fn tap_element_falls_back_only_when_nothing_happened() {
    use crate::fake::FailMode;
    // NotFound / Unsupported from the inspector: pixel tap instead.
    for mode in [FailMode::NotFound, FailMode::Unsupported] {
        let f = FakeBackend {
            fail_kind: Some(("press", mode)),
            ..FakeBackend::new().with_element_actions()
        };
        let (s, fake) = server_with(f);
        let r = ok(s
            .tap_element(Parameters(TapElementArgs {
                text: "Log In".into(),
            }))
            .await);
        assert!(!is_error(&r), "{mode:?}: {}", text(&r));
        let calls = fake.calls();
        assert!(calls.contains(&press_of("Log In", "Button")), "{calls:?}");
        assert!(
            calls.contains(&Call::Tap(Point { x: 70.0, y: 120.0 })),
            "{calls:?}"
        );
    }
    // Timeout / protocol errors may mean the press ran: report, never tap as well.
    for mode in [FailMode::Timeout, FailMode::Protocol] {
        let f = FakeBackend {
            fail_kind: Some(("press", mode)),
            ..FakeBackend::new().with_element_actions()
        };
        let (s, fake) = server_with(f);
        let r = ok(s
            .tap_element(Parameters(TapElementArgs {
                text: "Log In".into(),
            }))
            .await);
        assert!(is_error(&r), "{mode:?}");
        assert!(text(&r).contains("Hint:"));
        assert!(
            !fake.calls().iter().any(|c| matches!(c, Call::Tap(_))),
            "{mode:?}: {:?}",
            fake.calls()
        );
    }
}

#[tokio::test]
async fn tap_element_without_capability_taps() {
    let (s, fake) = server();
    let r = ok(s
        .tap_element(Parameters(TapElementArgs {
            text: "Log In".into(),
        }))
        .await);
    assert!(text(&r).starts_with("Tapped Button"), "{}", text(&r));
    assert!(!fake
        .calls()
        .iter()
        .any(|c| matches!(c, Call::Press(_) | Call::SetText(..))));
}

#[tokio::test]
async fn type_text_into_element_uses_set_text_or_tap_and_type() {
    let (s, fake) = server_with(fake_with_field());
    let r = ok(s
        .type_text(Parameters(TypeTextArgs {
            text: "a@b.c".into(),
            element: Some("email".into()),
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("replaced its contents"), "{}", text(&r));
    let calls = fake.calls();
    // "email" equals the identifier exactly, so that is the key sent.
    assert!(
        calls.contains(&Call::SetText(
            macbox_core::ElementTarget::identifier("email").with_role("TextField"),
            "a@b.c".into()
        )),
        "{calls:?}"
    );
    assert!(!calls
        .iter()
        .any(|c| matches!(c, Call::Tap(_) | Call::Type(_))));

    // Without the capability: tap the field's center, then type.
    let mut plain = fake_with_field();
    plain.element_actions = false;
    let (s, fake) = server_with(plain);
    let r = ok(s
        .type_text(Parameters(TypeTextArgs {
            text: "hi".into(),
            element: Some("Email".into()),
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    let calls = fake.calls();
    let tap = calls
        .iter()
        .position(|c| *c == Call::Tap(Point { x: 120.0, y: 315.0 }));
    let typ = calls.iter().position(|c| *c == Call::Type("hi".into()));
    assert!(tap.is_some() && typ > tap, "{calls:?}");

    // Unknown field: NotFound with the on-screen labels, nothing typed.
    let (s, fake) = server_with(fake_with_field());
    let r = ok(s
        .type_text(Parameters(TypeTextArgs {
            text: "hi".into(),
            element: Some("Password".into()),
        }))
        .await);
    assert!(is_error(&r));
    assert!(text(&r).contains("On screen:"), "{}", text(&r));
    assert!(!fake
        .calls()
        .iter()
        .any(|c| matches!(c, Call::Type(_) | Call::SetText(..))));
}

#[tokio::test]
async fn act_steps_use_element_actions() {
    let (s, fake) = server_with(fake_with_field());
    let args: ActArgs = serde_json::from_value(json!({"steps": [
        {"type": {"text": "note 1", "element": "Email"}},
        {"tap_element": {"text": "Log In"}},
        {"type": {"text": "x"}}
    ]}))
    .unwrap();
    let r = ok(s.act(Parameters(args)).await);
    assert!(!is_error(&r), "{}", text(&r));
    assert!(
        text(&r).contains("type (6 chars) into \"Email\""),
        "{}",
        text(&r)
    );
    let calls = fake.calls();
    let want = [
        Call::SetText(
            macbox_core::ElementTarget::label("Email").with_role("TextField"),
            "note 1".into(),
        ),
        press_of("Log In", "Button"),
        Call::Type("x".into()),
    ];
    let got: Vec<_> = calls
        .into_iter()
        .filter(|c| matches!(c, Call::SetText(..) | Call::Press(_) | Call::Type(_)))
        .collect();
    assert_eq!(got, want);
}

#[tokio::test]
async fn explicit_targets_and_raw_tree() {
    let (s, fake) = server_with(fake_with_field());
    let r = ok(s
        .ui_tree(Parameters(UiTreeArgs {
            max_depth: None,
            raw: Some(true),
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("\"path\":\"0/0/2\""), "{}", text(&r));
    let r = ok(s
        .type_text(Parameters(TypeTextArgs {
            text: "note".into(),
            element: Some("path:0/0/2".into()),
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    let r = ok(s
        .tap_element(Parameters(TapElementArgs {
            text: "id:add".into(),
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    let calls = fake.calls();
    assert!(calls.contains(&Call::SetText(
        macbox_core::ElementTarget::path("0/0/2"),
        "note".into()
    )));
    assert!(calls.contains(&Call::Press(macbox_core::ElementTarget::identifier("add"))));
    // No ui_tree needed for exact targets, and no pixel input.
    assert!(!calls
        .iter()
        .any(|c| matches!(c, Call::UiTree | Call::Tap(_) | Call::Type(_))));

    // Without element actions: explicit targets and raw trees are unsupported, nothing sent.
    let (s, fake) = server();
    let r = ok(s
        .type_text(Parameters(TypeTextArgs {
            text: "x".into(),
            element: Some("path:0/0/2".into()),
        }))
        .await);
    assert!(is_error(&r));
    let r = ok(s
        .ui_tree(Parameters(UiTreeArgs {
            max_depth: None,
            raw: Some(true),
        }))
        .await);
    assert!(is_error(&r));
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());
}
