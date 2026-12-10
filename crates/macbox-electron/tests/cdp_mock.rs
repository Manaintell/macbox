//! CdpClient against the mock CDP server.

mod common;

use std::time::Duration;

use macbox_core::Error;
use macbox_electron::devtools::{list_targets, pick_page_target};
use macbox_electron::{CdpClient, CdpOptions};
use serde_json::json;

fn opts() -> CdpOptions {
    CdpOptions {
        request_timeout: Duration::from_secs(5),
        init_commands: vec![("Runtime.enable".into(), json!({}))],
        ..CdpOptions::default()
    }
}

#[tokio::test]
async fn lists_targets_over_http() {
    let m = common::start().await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let ts = list_targets(&http, m.port, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(ts.len(), 2);
    let t = pick_page_target(&ts).unwrap();
    assert_eq!(t.id, "MOCKPAGE");
    assert_eq!(
        t.web_socket_debugger_url.as_deref(),
        Some(m.page_ws_url().as_str())
    );
}

#[tokio::test]
async fn correlates_concurrent_calls_and_fans_out_events() {
    let m = common::start().await;
    let c = CdpClient::new(&m.page_ws_url(), opts());
    let mut events = c.subscribe();
    c.connect_now().await.unwrap();
    // Event triggered by the init command arrives because we subscribed first.
    let ev = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ev.method, "Runtime.consoleAPICalled");
    assert_eq!(ev.params["args"][0]["value"], "hello from renderer");

    let (a, b, t) = tokio::join!(
        c.call("Page.captureScreenshot", json!({"format":"png"})),
        c.call("Accessibility.getFullAXTree", json!({})),
        c.call("DOM.getBoxModel", json!({"backendNodeId": 11})),
    );
    assert!(a.unwrap()["data"].as_str().unwrap().starts_with("iVBOR"));
    assert_eq!(b.unwrap()["nodes"].as_array().unwrap().len(), 4);
    assert_eq!(t.unwrap()["model"]["width"], 80);
    assert_eq!(m.methods()[0], "Runtime.enable");
    assert!(c.is_connected().await);
}

#[tokio::test]
async fn errors_and_timeouts() {
    let m = common::start().await;
    let c = CdpClient::connect(
        &m.page_ws_url(),
        CdpOptions {
            request_timeout: Duration::from_millis(300),
            ..CdpOptions::default()
        },
    )
    .await
    .unwrap();
    let e = c.call("Nope.method", json!({})).await.unwrap_err();
    assert!(
        matches!(&e, Error::Protocol(s) if s.contains("-32601")),
        "{e}"
    );
    let e = c.call("Test.hang", json!({})).await.unwrap_err();
    assert!(matches!(e, Error::Timeout(..)), "{e}");
    // The connection is still usable after a timed-out request.
    c.call("Input.insertText", json!({"text":"x"}))
        .await
        .unwrap();
}

#[tokio::test]
async fn reconnects_after_close_and_reruns_init() {
    let m = common::start().await;
    let c = CdpClient::connect(&m.page_ws_url(), opts()).await.unwrap();
    let e = c.call("Test.drop", json!({})).await.unwrap_err();
    assert!(matches!(e, Error::Protocol(_)), "{e}");
    // Wait for the reader to notice the close.
    for _ in 0..50 {
        if !c.is_connected().await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!c.is_connected().await);
    c.call("Input.insertText", json!({"text":"again"}))
        .await
        .unwrap();
    assert_eq!(
        m.ws_connections.load(std::sync::atomic::Ordering::SeqCst),
        2
    );
    assert_eq!(
        m.calls_of("Runtime.enable").len(),
        2,
        "init commands re-sent on reconnect"
    );
    assert_eq!(m.calls_of("Test.drop").len(), 1, "never replayed");
}

#[tokio::test]
async fn connect_failure_and_closed_client() {
    // Nothing listens on this port (bound then dropped).
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let e = CdpClient::connect(
        &format!("ws://127.0.0.1:{port}/devtools/page/x"),
        CdpOptions {
            connect_attempts: 2,
            connect_timeout: Duration::from_secs(2),
            ..CdpOptions::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(e, Error::Protocol(_)), "{e}");

    let m = common::start().await;
    let c = CdpClient::connect(&m.page_ws_url(), CdpOptions::default())
        .await
        .unwrap();
    c.close().await;
    assert!(c
        .call("Input.insertText", json!({"text":"x"}))
        .await
        .is_err());
}
