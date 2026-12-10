//! Tests for the batched observe → act loop: `act`, `observe`, `wait_for` and the screenshot
//! payload options, against [`FakeBackend`], plus an MCP round trip and a size measurement.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use macbox_core::{ImageFormat, MacboxConfig, Point, Rect, Screenshot, UiNode};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::args::*;
use crate::fake::{Call, FailMode, FakeBackend};
use crate::observe::StateToken;
use crate::MacboxServer;

// ------------------------------------------------------------------ helpers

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

/// The decoded bytes and mime type of every image block.
fn images(r: &CallToolResult) -> Vec<(Vec<u8>, String)> {
    to_json(r)["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "image")
        .map(|c| {
            (
                base64::engine::general_purpose::STANDARD
                    .decode(c["data"].as_str().unwrap())
                    .unwrap(),
                c["mimeType"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn is_error(r: &CallToolResult) -> bool {
    r.is_error == Some(true)
}

fn ok(r: std::result::Result<CallToolResult, rmcp::ErrorData>) -> CallToolResult {
    r.expect("tool errors must be CallToolResult, never protocol errors")
}

/// The `state: <token>` of an observe reply.
fn state_of(r: &CallToolResult) -> String {
    let t = text(r);
    let i = t.find("state: ").expect("state token") + "state: ".len();
    t[i..].split_whitespace().next().unwrap().to_string()
}

fn steps(v: Value) -> Vec<ActStep> {
    serde_json::from_value(v).expect("valid steps")
}

/// A real PNG (decodable) of `w`x`h` pixels with some structure in it.
fn real_png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        let band = (y / 40) % 2 == 0;
        image::Rgb([
            (x * 255 / w.max(1)) as u8,
            if band { 230 } else { 30 },
            (y * 255 / h.max(1)) as u8,
        ])
    });
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

/// A synthetic but UI-like PNG: white background, rows of glyph-like dark strokes, coloured
/// icons, separators, and a noisy "photo" banner (deterministic LCG noise).
fn ui_like_png(w: u32, h: u32) -> Vec<u8> {
    let mut seed: u32 = 12345;
    let mut rnd = move || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        seed >> 16
    };
    let mut img = image::RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]));
    let banner = h / 8;
    for y in 0..banner {
        for x in 0..w {
            let n = (rnd() % 60) as u8;
            img.put_pixel(x, y, image::Rgb([90 + n, 140 + n / 2, 200 - n]));
        }
    }
    let row_h = 132;
    let mut y0 = banner + 20;
    while y0 + row_h < h {
        // Icon.
        let c = image::Rgb([(rnd() % 200) as u8, (rnd() % 200) as u8, 255]);
        for y in y0 + 24..y0 + 108 {
            for x in 48..132 {
                img.put_pixel(x, y, c);
            }
        }
        // "Text": glyph-ish strokes.
        let mut x = 180;
        let words = 2 + rnd() % 4;
        for _ in 0..words {
            let len = 4 + rnd() % 8;
            for _ in 0..len {
                let gw = 14 + rnd() % 10;
                for gy in y0 + 45..y0 + 90 {
                    for gx in x..(x + gw).min(w) {
                        if rnd() % 3 == 0 {
                            img.put_pixel(gx, gy, image::Rgb([20, 20, 20]));
                        }
                    }
                }
                x += gw + 4;
            }
            x += 24;
        }
        // Separator.
        for x in 180..w {
            img.put_pixel(x, y0 + row_h - 2, image::Rgb([220, 220, 225]));
        }
        y0 += row_h;
    }
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

fn node(role: &str, label: Option<&str>, f: (f64, f64, f64, f64), kids: Vec<UiNode>) -> UiNode {
    UiNode {
        role: role.into(),
        label: label.map(Into::into),
        frame: Rect {
            x: f.0,
            y: f.1,
            width: f.2,
            height: f.3,
        },
        enabled: true,
        visible: true,
        children: kids,
        ..Default::default()
    }
}

/// A 100x200-point screen with two buttons, a field and a text, plus a 3x (300x600 px) PNG.
fn small_screen() -> FakeBackend {
    let tree = node(
        "Application",
        Some("Demo"),
        (0.0, 0.0, 100.0, 200.0),
        vec![
            node("Button", Some("Log In"), (10.0, 20.0, 80.0, 20.0), vec![]),
            node("TextField", Some("Email"), (10.0, 60.0, 80.0, 20.0), vec![]),
            node(
                "StaticText",
                Some("Welcome back"),
                (10.0, 100.0, 80.0, 20.0),
                vec![],
            ),
            node("Button", Some("Sign Up"), (10.0, 140.0, 80.0, 20.0), vec![]),
        ],
    );
    FakeBackend {
        tree,
        shot: Some(Screenshot::from_bytes(real_png(300, 600))),
        ..FakeBackend::new()
    }
}

fn with_label(mut tree: UiNode, label: &str) -> UiNode {
    tree.children.push(node(
        "StaticText",
        Some(label),
        (0.0, 400.0, 100.0, 20.0),
        vec![],
    ));
    tree
}

// ------------------------------------------------------------------ act

#[tokio::test(start_paused = true)]
async fn act_runs_every_step_kind_in_order() {
    let (s, fake) = server();
    let r = ok(s
        .act(Parameters(ActArgs {
            steps: steps(json!([
                {"launch": {"bundle_id": "com.x.y"}},
                {"wait_for_element": {"text": "Log In", "timeout_ms": 1000}},
                {"tap_element": {"text": "Log In"}},
                {"tap": {"x": 5, "y": 6}},
                {"type": {"text": "hello"}},
                {"swipe": {"from_x": 10, "from_y": 700, "to_x": 10, "to_y": 100}},
                {"button": {"name": "home"}},
                {"wait": {"ms": 250}},
                {"terminate": {"bundle_id": "com.x.y"}}
            ])),
            observe: None,
        }))
        .await);
    let t = text(&r);
    assert!(!is_error(&r), "{t}");
    assert!(t.starts_with("act: 9 of 9 steps ok"), "{t}");
    for (i, needle) in [
        "ok launch \"com.x.y\": Launched com.x.y.",
        "ok wait_for_element \"Log In\": Found Button \"Log In\" at (70, 120)",
        "ok tap_element \"Log In\": Tapped Button \"Log In\" at (70, 120).",
        "ok tap (5, 6): Tapped (5, 6).",
        "ok type (5 chars): Typed 5 characters.",
        "ok swipe (10, 700) -> (10, 100)",
        "ok button \"home\": Pressed home.",
        "ok wait 250 ms: Waited 250 ms.",
        "ok terminate \"com.x.y\": Terminated com.x.y.",
    ]
    .iter()
    .enumerate()
    {
        assert!(t.contains(&format!("{}. {needle}", i + 1)), "{needle}\n{t}");
    }
    let calls = fake.calls();
    let kinds: Vec<&str> = calls.iter().map(Call::kind).collect();
    assert_eq!(
        kinds,
        vec![
            "launch",
            "ui_tree",
            "ui_tree",
            "tap",
            "tap",
            "type",
            "swipe",
            "button",
            "terminate"
        ]
    );
    assert_eq!(calls[3], Call::Tap(Point { x: 70.0, y: 120.0 }));
    assert_eq!(calls[4], Call::Tap(Point { x: 5.0, y: 6.0 }));
    assert_eq!(calls[5], Call::Type("hello".into()));
    match &calls[6] {
        Call::Swipe(sw) => assert_eq!(sw.duration, crate::DEFAULT_SWIPE_SECONDS),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn act_stops_at_first_failure_and_skips_the_rest() {
    let (s, fake) = server();
    let r = ok(s
        .act(Parameters(ActArgs {
            steps: steps(json!([
                {"tap": {"x": 1, "y": 2}},
                {"tap_element": {"text": "Checkout"}},
                {"type": {"text": "never"}},
                {"button": {"name": "home"}}
            ])),
            observe: None,
        }))
        .await);
    assert!(is_error(&r));
    let t = text(&r);
    assert!(
        t.starts_with("act: step 2 of 4 (tap_element) FAILED; 1 ok, 2 skipped."),
        "{t}"
    );
    assert!(t.contains("1. ok tap (1, 2)"), "{t}");
    assert!(
        t.contains("2. FAILED tap_element \"Checkout\": tap_element failed: not found"),
        "{t}"
    );
    assert!(t.contains("On screen: Demo | Log In | Sign Up"), "{t}");
    assert!(t.contains("Hint: "), "{t}");
    assert!(t.contains("3. skipped type (5 chars)"), "{t}");
    assert!(t.contains("4. skipped button \"home\""), "{t}");
    assert_eq!(
        fake.calls(),
        vec![Call::Tap(Point { x: 1.0, y: 2.0 }), Call::UiTree],
        "nothing after the failing step reaches the backend"
    );

    // A backend error in a middle step: same semantics, with the backend's message.
    let (s, fake) = server_with(FakeBackend::failing_kind("type", FailMode::Protocol));
    let r = ok(s
        .act(Parameters(ActArgs {
            steps: steps(json!([{"type": {"text": "a"}}, {"tap": {"x": 1, "y": 1}}])),
            observe: None,
        }))
        .await);
    assert!(is_error(&r));
    assert!(text(&r).contains(
        "1. FAILED type (1 chars): type_text failed: protocol error: injected type failure"
    ));
    assert_eq!(fake.calls(), vec![Call::Type("a".into())]);

    // Validation failures inside a step are step failures too.
    let (s, fake) = server();
    let r = ok(s
        .act(Parameters(ActArgs {
            steps: steps(json!([{"tap": {"x": -1, "y": 1}}, {"wait": {"ms": 1}}])),
            observe: None,
        }))
        .await);
    assert!(
        is_error(&r) && text(&r).contains("non-negative"),
        "{}",
        text(&r)
    );
    assert!(fake.calls().is_empty());
}

#[tokio::test]
async fn act_validates_the_batch() {
    let (s, fake) = server();
    let r = ok(s.act(Parameters(ActArgs::default())).await);
    assert!(is_error(&r) && text(&r).contains("must not be empty"));
    let many = vec![json!({"wait": {"ms": 0}}); crate::MAX_ACT_STEPS + 1];
    let r = ok(s
        .act(Parameters(ActArgs {
            steps: steps(Value::Array(many)),
            observe: None,
        }))
        .await);
    assert!(
        is_error(&r) && text(&r).contains("at most 50 steps"),
        "{}",
        text(&r)
    );
    let r = ok(s
        .act(Parameters(ActArgs {
            steps: steps(json!([{"wait": {"ms": crate::MAX_SLEEP_MS + 1}}])),
            observe: None,
        }))
        .await);
    assert!(
        is_error(&r) && text(&r).contains("wait ms must be at most"),
        "{}",
        text(&r)
    );
    assert!(fake.calls().is_empty());

    // Unknown step kinds and extra keys are schema errors (rejected before running anything).
    assert!(serde_json::from_value::<Vec<ActStep>>(json!([{"click": {"x": 1}}])).is_err());
    assert!(serde_json::from_value::<Vec<ActStep>>(json!([{"tap": {"x": 1}}])).is_err());
}

#[tokio::test]
async fn act_returns_the_observation_even_after_a_failure() {
    let (s, _) = server_with(small_screen());
    let obs = ObserveArgs {
        only_interactive: Some(true),
        ..Default::default()
    };
    let r = ok(s
        .act(Parameters(ActArgs {
            steps: steps(json!([{"tap_element": {"text": "Log In"}}])),
            observe: Some(obs.clone()),
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    let t = text(&r);
    assert!(t.contains("Button \"Log In\" @50,30 80x20"), "{t}");
    assert!(!t.contains("Welcome back"), "only_interactive: {t}");
    assert_eq!(images(&r).len(), 1);

    let r = ok(s
        .act(Parameters(ActArgs {
            steps: steps(json!([{"tap_element": {"text": "Nope"}}])),
            observe: Some(obs),
        }))
        .await);
    assert!(is_error(&r));
    let t = text(&r);
    assert!(
        t.contains("FAILED") && t.contains("Button \"Sign Up\""),
        "{t}"
    );
    assert_eq!(images(&r).len(), 1);
}

#[tokio::test]
async fn act_reports_a_failed_final_observe_without_failing_the_steps() {
    let fake = FakeBackend {
        fail_kind: Some(("screenshot", FailMode::Protocol)),
        ..FakeBackend::new()
    };
    let (s, _) = server_with(fake);
    let r = ok(s
        .act(Parameters(ActArgs {
            steps: steps(json!([{"tap": {"x": 1, "y": 1}}])),
            observe: Some(ObserveArgs {
                include_tree: Some(false),
                ..Default::default()
            }),
        }))
        .await);
    assert!(!is_error(&r), "the steps succeeded: {}", text(&r));
    let t = text(&r);
    assert!(
        t.contains("final observe failed (do not re-run the steps"),
        "{t}"
    );
    assert!(t.contains("injected screenshot failure"), "{t}");
}

// ------------------------------------------------------------------ observe

#[tokio::test]
async fn observe_returns_point_scaled_jpeg_and_compact_tree() {
    let (s, fake) = server_with(small_screen());
    let r = ok(s.observe(Parameters(ObserveArgs::default())).await);
    assert!(!is_error(&r), "{}", text(&r));
    let t = text(&r);
    assert!(t.contains("Screenshot 100x200 px image/"), "{t}");
    assert!(t.contains("(device original 300x600 px)"), "{t}");
    assert!(t.contains("1 image px = 1 device point"), "{t}");
    assert!(t.contains("scale 3.00x"), "{t}");
    assert!(t.contains("UI (5 of 5 nodes, device points"), "{t}");
    assert!(t.contains("\n  Button \"Log In\" @50,30 80x20\n"), "{t}");
    assert!(
        t.contains("\n  StaticText \"Welcome back\" @50,110 80x20"),
        "{t}"
    );
    let imgs = images(&r);
    assert_eq!(imgs.len(), 1);
    let shot = Screenshot::from_bytes(imgs[0].0.clone());
    assert_eq!((shot.width, shot.height), (100, 200));
    // auto picks the smaller encoding; forcing jpeg gives jpeg.
    assert_eq!(imgs[0].1, shot.format.mime());
    let r = ok(s
        .observe(Parameters(ObserveArgs {
            image_format: Some("jpeg".into()),
            include_tree: Some(false),
            ..Default::default()
        }))
        .await);
    let shot = Screenshot::from_bytes(images(&r).remove(0).0);
    assert_eq!((shot.format, shot.width), (ImageFormat::Jpeg, 100));
    // Content order: text first, then the image.
    assert_eq!(to_json(&r)["content"][1]["type"], "image");
    assert_eq!(
        fake.calls(),
        vec![Call::UiTree, Call::Screenshot, Call::Screenshot]
    );
}

#[tokio::test]
async fn observe_filters_state_what_they_omit() {
    let (s, _) = server_with(small_screen());
    let r = ok(s
        .observe(Parameters(ObserveArgs {
            include_screenshot: Some(false),
            only_interactive: Some(true),
            ..Default::default()
        }))
        .await);
    let t = text(&r);
    assert!(images(&r).is_empty());
    assert!(t.contains("UI (3 of 5 nodes, interactive only"), "{t}");
    assert!(
        t.contains("[omitted: 2 non-interactive hidden by only_interactive]"),
        "{t}"
    );
    assert!(
        t.contains("\nButton \"Log In\" @50,30 80x20\nTextField \"Email\""),
        "{t}"
    );

    let r = ok(s
        .observe(Parameters(ObserveArgs {
            include_screenshot: Some(false),
            max_nodes: Some(2),
            max_depth: Some(0),
            ..Default::default()
        }))
        .await);
    let t = text(&r);
    assert!(t.contains("4 below max_depth 0"), "{t}");
    assert!(t.contains("Application \"Demo\" @50,100 100x200 +4"), "{t}");

    let r = ok(s
        .observe(Parameters(ObserveArgs {
            include_screenshot: Some(false),
            max_nodes: Some(2),
            ..Default::default()
        }))
        .await);
    assert!(text(&r).contains("3 over max_nodes 2"), "{}", text(&r));
}

#[tokio::test]
async fn observe_change_detection() {
    let base = small_screen().tree.clone();
    let changed = with_label(base.clone(), "Error: wrong password");
    let fake = FakeBackend {
        trees: std::sync::Mutex::new(vec![base.clone(), base.clone(), base, changed].into()),
        ..small_screen()
    };
    let (s, fake) = server_with(fake);
    let first = ok(s.observe(Parameters(ObserveArgs::default())).await);
    let token = state_of(&first);
    assert!(token.starts_with('t') && token.contains(".s"), "{token}");

    // Same screen, same options: one short text block, no image.
    let r = ok(s
        .observe(Parameters(ObserveArgs {
            since: Some(token.clone()),
            ..Default::default()
        }))
        .await);
    assert!(
        text(&r).starts_with("Unchanged since `since`"),
        "{}",
        text(&r)
    );
    assert!(images(&r).is_empty());
    assert_eq!(to_json(&r)["content"].as_array().unwrap().len(), 1);
    assert_eq!(state_of(&r), token);

    // since="last" uses the server-side memory; different options are never "unchanged".
    let r = ok(s
        .observe(Parameters(ObserveArgs {
            since: Some("last".into()),
            only_interactive: Some(true),
            ..Default::default()
        }))
        .await);
    assert!(!text(&r).starts_with("Unchanged"), "{}", text(&r));
    assert!(
        text(&r).contains("Screenshot: unchanged since `since`."),
        "{}",
        text(&r)
    );
    assert!(images(&r).is_empty());

    // The tree changes (a new label appears): the tree comes back, the screenshot does not.
    let r = ok(s
        .observe(Parameters(ObserveArgs {
            since: Some(token.clone()),
            ..Default::default()
        }))
        .await);
    let t = text(&r);
    assert!(t.contains("Error: wrong password"), "{t}");
    assert!(t.contains("Screenshot: unchanged"), "{t}");
    assert!(images(&r).is_empty());
    assert_ne!(state_of(&r), token);
    assert_eq!(
        StateToken::parse(&state_of(&r)).shot,
        StateToken::parse(&token).shot
    );
    assert_eq!(fake.calls().len(), 8);

    // A garbage token simply means "send everything".
    let r = ok(s
        .observe(Parameters(ObserveArgs {
            since: Some("bogus".into()),
            ..Default::default()
        }))
        .await);
    assert_eq!(images(&r).len(), 1);
}

#[tokio::test]
async fn observe_change_detection_sees_changes_hidden_by_filters() {
    // A new non-interactive label must not read as "unchanged" under only_interactive: the
    // hash covers the raw tree, not the filtered rendering.
    let base = small_screen().tree.clone();
    let changed = with_label(base.clone(), "Error: wrong password");
    let (s, _) = server_with(FakeBackend::with_trees(vec![base, changed]));
    let args = |since: Option<String>| ObserveArgs {
        include_screenshot: Some(false),
        only_interactive: Some(true),
        since,
        ..Default::default()
    };
    let first = ok(s.observe(Parameters(args(None))).await);
    let r = ok(s.observe(Parameters(args(Some(state_of(&first))))).await);
    assert!(!text(&r).contains("unchanged since"), "{}", text(&r));
    assert!(!text(&r).starts_with("Unchanged"), "{}", text(&r));
}

#[tokio::test]
async fn observe_degrades_when_one_part_is_unavailable() {
    // No UI tree on this backend: still a screenshot, with the reason.
    let fake = FakeBackend {
        fail_kind: Some(("ui_tree", FailMode::Unsupported)),
        ..small_screen()
    };
    let (s, _) = server_with(fake);
    let r = ok(s.observe(Parameters(ObserveArgs::default())).await);
    assert!(!is_error(&r), "{}", text(&r));
    let t = text(&r);
    assert!(t.contains("UI tree unavailable (screenshot only)"), "{t}");
    assert!(t.contains("WebDriverAgent"), "{t}");
    assert!(t.contains("Device-point scale unknown"), "{t}");
    assert_eq!(images(&r).len(), 1);
    // Without a tree and nothing remembered, the image is sent at full size.
    let shot = Screenshot::from_bytes(images(&r)[0].0.clone());
    assert_eq!((shot.width, shot.height), (300, 600));
    // ... but an explicit max_width is honoured and the pixel ratio stated.
    let r = ok(s
        .observe(Parameters(ObserveArgs {
            max_width: Some(150),
            ..Default::default()
        }))
        .await);
    assert!(
        text(&r).contains("1 image px = 2.0000 screenshot px"),
        "{}",
        text(&r)
    );

    // Both parts failing is an error.
    let (s, _) = server_with(FakeBackend::failing("down"));
    assert!(is_error(&ok(s
        .observe(Parameters(ObserveArgs::default()))
        .await)));
    // Tree only, failing: error.
    let (s, _) = server_with(FakeBackend::failing_kind("ui_tree", FailMode::Protocol));
    let r = ok(s
        .observe(Parameters(ObserveArgs {
            include_screenshot: Some(false),
            ..Default::default()
        }))
        .await);
    assert!(is_error(&r));
}

#[tokio::test]
async fn observe_does_not_trust_a_root_frame_with_the_wrong_aspect() {
    // Portrait root frame (a window, or a stale orientation) but a landscape screenshot:
    // no point scale is claimed and the image is not shrunk to the frame width.
    let fake = FakeBackend {
        shot: Some(Screenshot::from_bytes(real_png(600, 300))),
        ..small_screen()
    };
    let (s, _) = server_with(fake);
    let r = ok(s.observe(Parameters(ObserveArgs::default())).await);
    let t = text(&r);
    assert!(!t.contains("1 image px = 1 device point"), "{t}");
    assert!(t.contains("Device-point scale unknown"), "{t}");
    let shot = Screenshot::from_bytes(images(&r).remove(0).0);
    assert_eq!((shot.width, shot.height), (600, 300));
    // The explicit-width path says the same.
    let r = ok(s
        .screenshot(Parameters(ScreenshotArgs {
            max_width: Some(300),
            quality: None,
        }))
        .await);
    assert!(
        text(&r).contains("device-point scale unknown"),
        "{}",
        text(&r)
    );
}

#[tokio::test]
async fn observe_handles_rgba_screenshots() {
    // Real PNG screenshots usually carry an alpha channel; JPEG output must drop it.
    let img = image::RgbaImage::from_fn(300, 600, |x, y| {
        image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 200])
    });
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let fake = FakeBackend {
        shot: Some(Screenshot::from_bytes(png)),
        ..small_screen()
    };
    let (s, _) = server_with(fake);
    for fmt in ["jpeg", "png", "auto"] {
        let r = ok(s
            .observe(Parameters(ObserveArgs {
                image_format: Some(fmt.into()),
                ..Default::default()
            }))
            .await);
        assert!(!text(&r).contains("Note:"), "{fmt}: {}", text(&r));
        let shot = Screenshot::from_bytes(images(&r).remove(0).0);
        assert_eq!((shot.width, shot.height), (100, 200), "{fmt}");
    }
}

#[tokio::test]
async fn observe_argument_validation() {
    let (s, fake) = server();
    let bad = [
        ObserveArgs {
            include_screenshot: Some(false),
            include_tree: Some(false),
            ..Default::default()
        },
        ObserveArgs {
            image_format: Some("gif".into()),
            ..Default::default()
        },
        ObserveArgs {
            quality: Some(0),
            ..Default::default()
        },
    ];
    for a in bad {
        assert!(is_error(&ok(s.observe(Parameters(a)).await)));
    }
    assert!(fake.calls().is_empty());
}

#[tokio::test]
async fn observe_png_full_resolution_and_custom_width() {
    let (s, _) = server_with(small_screen());
    let r = ok(s
        .observe(Parameters(ObserveArgs {
            include_tree: Some(true),
            max_width: Some(0),
            image_format: Some("png".into()),
            ..Default::default()
        }))
        .await);
    let (bytes, mime) = images(&r).remove(0);
    assert_eq!(mime, "image/png");
    let shot = Screenshot::from_bytes(bytes);
    assert_eq!((shot.width, shot.height), (300, 600));
    assert!(
        text(&r).contains("1 image px = 0.3333 device points"),
        "{}",
        text(&r)
    );
    assert!(
        text(&r).contains("tap x = image x × 0.3333"),
        "{}",
        text(&r)
    );

    let r = ok(s
        .observe(Parameters(ObserveArgs {
            max_width: Some(200),
            ..Default::default()
        }))
        .await);
    let shot = Screenshot::from_bytes(images(&r).remove(0).0);
    assert_eq!((shot.width, shot.height), (200, 400));
    assert!(
        text(&r).contains("1 image px = 0.5000 device points"),
        "{}",
        text(&r)
    );
}

// ------------------------------------------------------------------ screenshot options

#[tokio::test]
async fn screenshot_downscale_and_jpeg_keep_coordinates_explicit() {
    let (s, _) = server_with(small_screen());
    // No ui_tree seen yet: the point scale is unknown and said so.
    let r = ok(s
        .screenshot(Parameters(ScreenshotArgs {
            max_width: Some(150),
            quality: None,
        }))
        .await);
    let (bytes, mime) = images(&r).remove(0);
    assert_eq!(mime, "image/png", "format kept when no quality given");
    let shot = Screenshot::from_bytes(bytes);
    assert_eq!((shot.width, shot.height), (150, 300));
    let t = text(&r);
    assert!(t.contains("Screenshot 150x300 px (image/png"), "{t}");
    assert!(t.contains("device original 300x600 px"), "{t}");
    assert!(t.contains("1 image px = 2.0000 screenshot px"), "{t}");

    // After a ui_tree the screen size in points is known, so the exact mapping is stated.
    ok(s.ui_tree(Parameters(UiTreeArgs::default())).await);
    let r = ok(s
        .screenshot(Parameters(ScreenshotArgs {
            max_width: Some(150),
            quality: Some(60),
        }))
        .await);
    let (bytes, mime) = images(&r).remove(0);
    assert_eq!(mime, "image/jpeg");
    assert_eq!(Screenshot::from_bytes(bytes).width, 150);
    assert!(
        text(&r).contains("1 image px = 0.6667 device points"),
        "{}",
        text(&r)
    );

    // Quality alone re-encodes at full size.
    let r = ok(s
        .screenshot(Parameters(ScreenshotArgs {
            max_width: None,
            quality: Some(50),
        }))
        .await);
    let (bytes, mime) = images(&r).remove(0);
    assert_eq!(mime, "image/jpeg");
    assert_eq!(Screenshot::from_bytes(bytes).width, 300);
    assert!(
        text(&r).contains("1 image px = 0.3333 device points"),
        "{}",
        text(&r)
    );

    // Never upscales.
    let r = ok(s
        .screenshot(Parameters(ScreenshotArgs {
            max_width: Some(5000),
            quality: None,
        }))
        .await);
    assert_eq!(Screenshot::from_bytes(images(&r).remove(0).0).width, 300);

    assert!(is_error(&ok(s
        .screenshot(Parameters(ScreenshotArgs {
            max_width: None,
            quality: Some(101),
        }))
        .await)));
}

#[tokio::test]
async fn screenshot_options_fall_back_to_the_original_when_undecodable() {
    // The default fake PNG is only a header: it cannot be decoded.
    let (s, _) = server();
    let r = ok(s
        .screenshot(Parameters(ScreenshotArgs {
            max_width: Some(100),
            quality: None,
        }))
        .await);
    assert!(!is_error(&r));
    assert_eq!(images(&r)[0].0, crate::fake::png_bytes());
    assert!(text(&r).contains("could not decode"), "{}", text(&r));
}

// ------------------------------------------------------------------ wait_for

#[tokio::test(start_paused = true)]
async fn wait_for_polls_until_the_element_appears() {
    let base = FakeBackend::new().tree;
    let ready = with_label(base.clone(), "Welcome");
    let (s, fake) = server_with(FakeBackend::with_trees(vec![base.clone(), base, ready]));
    let r = ok(s
        .wait_for(Parameters(WaitForArgs {
            text: "Welcome".into(),
            timeout_ms: Some(5000),
            gone: None,
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    let t = text(&r);
    assert!(
        t.starts_with("Found StaticText \"Welcome\" at (50, 410)"),
        "{t}"
    );
    assert!(t.contains("(3 checks)"), "{t}");
    // Backoff: 100 ms then 150 ms between the three checks.
    assert!(t.contains("after 250 ms"), "{t}");
    assert_eq!(fake.calls().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn wait_for_gone_and_timeout() {
    let base = FakeBackend::new().tree;
    let spinner = with_label(base.clone(), "Loading");
    let (s, _) = server_with(FakeBackend::with_trees(vec![
        spinner.clone(),
        spinner,
        base,
    ]));
    let r = ok(s
        .wait_for(Parameters(WaitForArgs {
            text: "Loading".into(),
            timeout_ms: None,
            gone: Some(true),
        }))
        .await);
    assert!(
        text(&r).starts_with("'Loading' is gone after 250 ms (3 checks)."),
        "{}",
        text(&r)
    );

    let (s, fake) = server();
    let r = ok(s
        .wait_for(Parameters(WaitForArgs {
            text: "Never".into(),
            timeout_ms: Some(2000),
            gone: None,
        }))
        .await);
    assert!(is_error(&r));
    let t = text(&r);
    assert!(t.contains("'Never' did not appear within 2000 ms"), "{t}");
    assert!(t.contains("On screen: Demo | Log In | Sign Up"), "{t}");
    assert!(t.contains("raise timeout_ms"), "wait_for hint: {t}");
    // 100, 150, 225, 337, 506, then 1000 ms caps: 0 → 2000 ms is 7 checks.
    let n = fake.calls().len();
    assert!((6..=8).contains(&n), "{n} checks");

    let (s, _) = server();
    let r = ok(s
        .wait_for(Parameters(WaitForArgs {
            text: "Log In".into(),
            timeout_ms: Some(1000),
            gone: Some(true),
        }))
        .await);
    assert!(
        text(&r).contains("'Log In' was still on screen after 1000 ms"),
        "{}",
        text(&r)
    );
}

#[tokio::test(start_paused = true)]
async fn wait_for_retries_transient_errors_and_fails_fast_on_unsupported() {
    let fake = FakeBackend::new();
    fake.ui_tree_flakes
        .store(2, std::sync::atomic::Ordering::SeqCst);
    let (s, fake) = server_with(fake);
    let r = ok(s
        .wait_for(Parameters(WaitForArgs {
            text: "Log In".into(),
            timeout_ms: Some(5000),
            gone: None,
        }))
        .await);
    assert!(!is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("(3 checks)"), "{}", text(&r));
    assert_eq!(fake.calls().len(), 3);

    let (s, fake) = server_with(FakeBackend::failing_kind("ui_tree", FailMode::Unsupported));
    let r = ok(s
        .wait_for(Parameters(WaitForArgs {
            text: "Log In".into(),
            timeout_ms: Some(5000),
            gone: None,
        }))
        .await);
    assert!(is_error(&r));
    assert_eq!(
        fake.calls().len(),
        1,
        "no polling when the backend cannot list elements"
    );

    // Persistent errors are reported at the deadline.
    let (s, _) = server_with(FakeBackend::failing_kind("ui_tree", FailMode::Protocol));
    let r = ok(s
        .wait_for(Parameters(WaitForArgs {
            text: "Log In".into(),
            timeout_ms: Some(500),
            gone: None,
        }))
        .await);
    assert!(
        text(&r).contains("Last error: protocol error: injected ui_tree failure"),
        "{}",
        text(&r)
    );
    assert!(text(&r).contains("UI tree never read"), "{}", text(&r));

    let (s, _) = server();
    for bad in [
        WaitForArgs {
            text: " ".into(),
            ..Default::default()
        },
        WaitForArgs {
            text: "x".into(),
            timeout_ms: Some(crate::MAX_WAIT_MS + 1),
            gone: None,
        },
    ] {
        assert!(is_error(&ok(s.wait_for(Parameters(bad)).await)));
    }
}

// ------------------------------------------------------------------ MCP round trip

struct Client {
    reader: tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
    writer: tokio::io::WriteHalf<tokio::io::DuplexStream>,
}

impl Client {
    async fn send(&mut self, msg: Value) {
        let mut line = serde_json::to_vec(&msg).unwrap();
        line.push(b'\n');
        self.writer.write_all(&line).await.unwrap();
    }

    async fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await;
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
}

#[tokio::test]
async fn mcp_round_trip_batched_tools() {
    let (s, fake) = server_with(small_screen());
    let (client_io, server_io) = tokio::io::duplex(1 << 22);
    let (sr, sw) = tokio::io::split(server_io);
    let task = tokio::spawn(crate::serve_io(s, sr, sw));
    let (cr, cw) = tokio::io::split(client_io);
    let mut c = Client {
        reader: BufReader::new(cr).lines(),
        writer: cw,
    };
    c.request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "macbox-test", "version": "0" }
        }),
    )
    .await;
    c.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
        .await;

    let list = c.request(2, "tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    let tool = |n: &str| tools.iter().find(|t| t["name"] == n).cloned().unwrap();
    let act_schema = tool("act")["inputSchema"].to_string();
    for step in [
        "\"tap\"",
        "\"tap_element\"",
        "\"swipe\"",
        "\"type\"",
        "\"button\"",
        "\"wait\"",
        "\"wait_for_element\"",
        "\"launch\"",
        "\"terminate\"",
    ] {
        assert!(
            act_schema.contains(step),
            "{step} missing from act schema: {act_schema}"
        );
    }
    assert!(tool("act")["inputSchema"]["required"]
        .as_array()
        .unwrap()
        .contains(&json!("steps")));
    for p in [
        "only_interactive",
        "since",
        "max_width",
        "max_nodes",
        "include_screenshot",
    ] {
        assert!(
            tool("observe")["inputSchema"]["properties"][p].is_object(),
            "{p}"
        );
    }
    assert!(tool("observe")["description"]
        .as_str()
        .unwrap()
        .starts_with("PREFERRED"));
    assert!(tool("wait_for")["inputSchema"]["properties"]["timeout_ms"].is_object());

    // `screenshot` with no `arguments` key at all still works (backward compatible).
    let shot = c
        .request(3, "tools/call", json!({ "name": "screenshot" }))
        .await;
    assert_ne!(shot["result"]["isError"], true, "{shot}");
    assert_eq!(shot["result"]["content"][0]["type"], "image");
    assert_eq!(shot["result"]["content"][0]["mimeType"], "image/png");

    let r = c
        .request(
            4,
            "tools/call",
            json!({ "name": "act", "arguments": {
                "steps": [{"tap_element": {"text": "Email"}}, {"type": {"text": "a@b.c"}}],
                "observe": {"only_interactive": true}
            }}),
        )
        .await;
    assert_ne!(r["result"]["isError"], true, "{r}");
    let content = r["result"]["content"].as_array().unwrap();
    assert!(content[0]["text"]
        .as_str()
        .unwrap()
        .starts_with("act: 2 of 2 steps ok"));
    assert!(content[1]["text"]
        .as_str()
        .unwrap()
        .contains("TextField \"Email\""));
    assert_eq!(content[2]["type"], "image");
    assert!(fake.calls().contains(&Call::Type("a@b.c".into())));

    let r = c
        .request(
            5,
            "tools/call",
            json!({ "name": "observe", "arguments": { "only_interactive": true, "since": "last" } }),
        )
        .await;
    let content = r["result"]["content"].as_array().unwrap();
    assert_eq!(content.len(), 1, "{r}");
    assert!(content[0]["text"]
        .as_str()
        .unwrap()
        .starts_with("Unchanged"));

    let r = c
        .request(
            6,
            "tools/call",
            json!({ "name": "act", "arguments": { "steps": [{"click": {}}] } }),
        )
        .await;
    assert_eq!(r["result"]["isError"], true, "{r}");

    let r = c
        .request(
            7,
            "tools/call",
            json!({ "name": "wait_for", "arguments": { "text": "Sign Up" } }),
        )
        .await;
    assert!(r["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .starts_with("Found Button \"Sign Up\""));

    drop(c);
    let res = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("server did not stop")
        .unwrap();
    assert!(res.is_ok(), "{res:?}");
}

// ------------------------------------------------------------------ measurement

/// A realistic iOS settings-style screen as WDA reports it: wrapper chains, a nav bar, a
/// search field, 24 table cells (icon + title + detail + chevron) and a 4-tab bar.
fn realistic_tree() -> UiNode {
    let mut cells = Vec::new();
    for i in 0..24 {
        let y = 150.0 + f64::from(i) * 44.0;
        let mut cell = node(
            "Cell",
            None,
            (0.0, y, 390.0, 44.0),
            vec![
                node("Image", Some("gear"), (16.0, y + 8.0, 28.0, 28.0), vec![]),
                node(
                    "StaticText",
                    Some(&format!("Setting {i}")),
                    (60.0, y + 12.0, 200.0, 20.0),
                    vec![],
                ),
                node(
                    "StaticText",
                    Some(if i % 2 == 0 { "On" } else { "Off" }),
                    (300.0, y + 12.0, 40.0, 20.0),
                    vec![],
                ),
                node(
                    "Image",
                    Some("chevron.forward"),
                    (360.0, y + 15.0, 10.0, 14.0),
                    vec![],
                ),
            ],
        );
        cell.identifier = Some(format!("settings.row.{i}"));
        // Rows scrolled below the tab bar are reported invisible, with their contents.
        if y >= 760.0 {
            fn hide(n: &mut UiNode) {
                n.visible = false;
                n.children.iter_mut().for_each(hide);
            }
            hide(&mut cell);
        }
        cells.push(cell);
    }
    let wrap = |n: UiNode| {
        node(
            "Other",
            None,
            n.frame_tuple(),
            vec![node("Other", None, n.frame_tuple(), vec![n])],
        )
    };
    let table = node("Table", None, (0.0, 140.0, 390.0, 620.0), cells);
    let nav = node(
        "NavigationBar",
        Some("Settings"),
        (0.0, 47.0, 390.0, 44.0),
        vec![
            node("Button", Some("Back"), (8.0, 47.0, 60.0, 44.0), vec![]),
            node(
                "StaticText",
                Some("Settings"),
                (150.0, 58.0, 90.0, 22.0),
                vec![],
            ),
            node("Button", Some("Edit"), (330.0, 47.0, 50.0, 44.0), vec![]),
        ],
    );
    let mut search = node(
        "SearchField",
        Some("Search"),
        (16.0, 95.0, 358.0, 36.0),
        vec![],
    );
    search.value = Some("Search".into());
    let tabs = node(
        "TabBar",
        Some("Tab Bar"),
        (0.0, 760.0, 390.0, 84.0),
        ["Home", "Search", "Inbox", "Profile"]
            .iter()
            .enumerate()
            .map(|(i, l)| {
                node(
                    "Button",
                    Some(l),
                    (f64::from(i as u32) * 97.5, 760.0, 97.5, 50.0),
                    vec![],
                )
            })
            .collect(),
    );
    let window = node(
        "Window",
        None,
        (0.0, 0.0, 390.0, 844.0),
        vec![wrap(nav), wrap(search), wrap(table), wrap(tabs)],
    );
    node(
        "Application",
        Some("Settings"),
        (0.0, 0.0, 390.0, 844.0),
        vec![window],
    )
}

trait FrameTuple {
    fn frame_tuple(&self) -> (f64, f64, f64, f64);
}
impl FrameTuple for UiNode {
    fn frame_tuple(&self) -> (f64, f64, f64, f64) {
        (
            self.frame.x,
            self.frame.y,
            self.frame.width,
            self.frame.height,
        )
    }
}

/// Bytes an MCP client receives for a result (the JSON-RPC `result` payload).
fn wire_bytes(r: &CallToolResult) -> usize {
    serde_json::to_vec(r).unwrap().len()
}

/// Rough model-side image cost: Claude bills ≈ w*h/750 tokens after fitting the image in
/// 1568 px on the long edge (an estimate, not a measurement).
fn image_tokens(w: u32, h: u32) -> u64 {
    let long = f64::from(w.max(h));
    let k = if long > 1568.0 { 1568.0 / long } else { 1.0 };
    let (w, h) = (f64::from(w) * k, f64::from(h) * k);
    (w * h / 750.0).round() as u64
}

#[tokio::test]
async fn measure_observe_vs_screenshot_plus_ui_tree() {
    let fake = FakeBackend {
        tree: realistic_tree(),
        // Synthetic 3x iPhone-sized image (real UI screenshots compress differently).
        shot: Some(Screenshot::from_bytes(ui_like_png(1170, 2532))),
        ..FakeBackend::new()
    };
    let (s, _) = server_with(fake);

    let raw_tree = ok(s.ui_tree(Parameters(UiTreeArgs::default())).await);
    let raw_shot = ok(s.screenshot(Parameters(ScreenshotArgs::default())).await);
    let tree_only = |only| ObserveArgs {
        include_screenshot: Some(false),
        only_interactive: Some(only),
        ..Default::default()
    };
    let compact = ok(s.observe(Parameters(tree_only(false))).await);
    let interactive = ok(s.observe(Parameters(tree_only(true))).await);
    let full = ok(s.observe(Parameters(ObserveArgs::default())).await);
    let unchanged = ok(s
        .observe(Parameters(ObserveArgs {
            since: Some("last".into()),
            ..Default::default()
        }))
        .await);

    let (tj, tc, ti) = (
        text(&raw_tree).len(),
        text(&compact).len(),
        text(&interactive).len(),
    );
    let raw_img = images(&raw_shot).remove(0);
    let obs_img = images(&full).remove(0);
    let obs_dims = Screenshot::from_bytes(obs_img.0.clone());
    let raw_total = wire_bytes(&raw_tree) + wire_bytes(&raw_shot);
    let obs_total = wire_bytes(&full);
    eprintln!("--- observe vs screenshot + ui_tree (realistic 24-row settings screen) ---");
    eprintln!(
        "tree text: ui_tree JSON {tj} B (~{} tok est) | observe compact {tc} B (~{} tok) = {:.0}% | only_interactive {ti} B (~{} tok) = {:.0}%",
        tj / 4,
        tc / 4,
        100.0 * tc as f64 / tj as f64,
        ti / 4,
        100.0 * ti as f64 / tj as f64
    );
    eprintln!(
        "image (synthetic UI-like): screenshot 1170x2532 PNG {} B (~{} img tok est) | observe {}x{} {} {} B (~{} img tok est)",
        raw_img.0.len(),
        image_tokens(1170, 2532),
        obs_dims.width,
        obs_dims.height,
        obs_img.1,
        obs_img.0.len(),
        image_tokens(obs_dims.width, obs_dims.height)
    );
    eprintln!(
        "wire (JSON result, base64 image): screenshot+ui_tree {raw_total} B in 2 calls | observe {obs_total} B in 1 call = {:.0}% | observe since=last (unchanged) {} B",
        100.0 * obs_total as f64 / raw_total as f64,
        wire_bytes(&unchanged)
    );
    eprintln!("--- observe only_interactive, first lines ---");
    for l in text(&interactive).lines().take(6) {
        eprintln!("{l}");
    }
    assert!(
        tc * 2 < tj,
        "compact tree should be < 50% of the JSON ({tc} vs {tj})"
    );
    assert!(ti < tc);
    assert_eq!((obs_dims.width, obs_dims.height), (390, 844));
    assert!(obs_total < raw_total);
    assert!(wire_bytes(&unchanged) < 200);
}
