//! Discovering the DevTools endpoint of a launched Electron/Chromium process.
//!
//! With `--remote-debugging-port=0 --user-data-dir=<dir>`, Chromium picks a free port, writes
//! `<dir>/DevToolsActivePort` (line 1: port, line 2: browser WebSocket path such as
//! `/devtools/browser/<uuid>`) and prints `DevTools listening on ws://...` to stderr. The HTTP
//! endpoint `GET /json/list` lists targets as `{id, type, title, url, webSocketDebuggerUrl}`.
//! These were checked against real Google Chrome on macOS (see the crate docs); Electron
//! embeds the same Chromium DevTools HTTP handler but was not run here.

use std::time::Duration;

use macbox_core::{Error, Result};
use serde::Deserialize;

/// File name Chromium writes into the user-data dir.
pub const DEVTOOLS_ACTIVE_PORT: &str = "DevToolsActivePort";

/// Prefix of Chromium's stderr line announcing the browser WebSocket.
pub const DEVTOOLS_LISTENING_PREFIX: &str = "DevTools listening on ";

/// Parsed `DevToolsActivePort`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevToolsActivePort {
    pub port: u16,
    /// Browser-target WebSocket path, e.g. `/devtools/browser/<uuid>`.
    pub browser_ws_path: String,
}

impl DevToolsActivePort {
    /// `ws://127.0.0.1:<port><path>`.
    pub fn browser_ws_url(&self) -> String {
        format!("ws://127.0.0.1:{}{}", self.port, self.browser_ws_path)
    }
}

/// Parse the contents of `DevToolsActivePort`.
///
/// # Errors
///
/// [`Error::Protocol`] if the file is incomplete (Chromium may be mid-write) or malformed.
pub fn parse_devtools_active_port(text: &str) -> Result<DevToolsActivePort> {
    let mut lines = text.lines().map(str::trim);
    let port_s = lines.next().unwrap_or_default();
    let port: u16 = port_s
        .parse()
        .map_err(|_| Error::protocol(format!("DevToolsActivePort: bad port line '{port_s}'")))?;
    if port == 0 {
        return Err(Error::protocol("DevToolsActivePort: port 0"));
    }
    let path = lines.next().unwrap_or_default();
    if !path.starts_with("/devtools/") {
        return Err(Error::protocol(format!(
            "DevToolsActivePort: bad or missing WebSocket path '{path}'"
        )));
    }
    Ok(DevToolsActivePort {
        port,
        browser_ws_path: path.to_string(),
    })
}

/// Parse a `DevTools listening on ws://127.0.0.1:<port>/devtools/browser/<id>` stderr line.
pub fn parse_devtools_listening_line(line: &str) -> Option<DevToolsActivePort> {
    let url = line.trim().strip_prefix(DEVTOOLS_LISTENING_PREFIX)?.trim();
    let rest = url.strip_prefix("ws://")?;
    let slash = rest.find('/')?;
    let (host, path) = rest.split_at(slash);
    let port: u16 = host.rsplit(':').next()?.parse().ok()?;
    if port == 0 || !path.starts_with("/devtools/") {
        return None;
    }
    Some(DevToolsActivePort {
        port,
        browser_ws_path: path.to_string(),
    })
}

/// One entry of `GET /json/list`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CdpTarget {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    /// Absent when another client is already attached to the target.
    #[serde(rename = "webSocketDebuggerUrl", default)]
    pub web_socket_debugger_url: Option<String>,
}

/// The app window to drive: the first `page` target that is not a DevTools window and has a
/// WebSocket URL.
pub fn pick_page_target(targets: &[CdpTarget]) -> Option<&CdpTarget> {
    targets.iter().find(|t| {
        t.kind == "page" && !t.url.starts_with("devtools://") && t.web_socket_debugger_url.is_some()
    })
}

/// `GET http://127.0.0.1:<port>/json/list`.
///
/// # Errors
///
/// [`Error::Protocol`] on HTTP or JSON errors, [`Error::Timeout`] after `timeout`.
pub async fn list_targets(
    http: &reqwest::Client,
    port: u16,
    timeout: Duration,
) -> Result<Vec<CdpTarget>> {
    let url = format!("http://127.0.0.1:{port}/json/list");
    let fut = async {
        let resp = http
            .get(&url)
            .send()
            .await
            .map_err(|e| Error::protocol(format!("GET {url}: {e}")))?;
        if !resp.status().is_success() {
            return Err(Error::protocol(format!(
                "GET {url}: HTTP {}",
                resp.status()
            )));
        }
        resp.json::<Vec<CdpTarget>>()
            .await
            .map_err(|e| Error::protocol(format!("GET {url}: {e}")))
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| Error::Timeout(timeout, format!("GET {url}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_active_port() {
        let p = parse_devtools_active_port("41235\n/devtools/browser/0b8a-11\n").unwrap();
        assert_eq!(p.port, 41235);
        assert_eq!(p.browser_ws_path, "/devtools/browser/0b8a-11");
        assert_eq!(
            p.browser_ws_url(),
            "ws://127.0.0.1:41235/devtools/browser/0b8a-11"
        );
        // Windows line endings / trailing spaces.
        assert_eq!(
            parse_devtools_active_port("9222\r\n/devtools/browser/x \r\n")
                .unwrap()
                .port,
            9222
        );
    }

    #[test]
    fn rejects_partial_or_bad_active_port() {
        for bad in [
            "",
            "41235",
            "41235\n",
            "abc\n/devtools/browser/x",
            "0\n/devtools/browser/x",
            "70000\n/devtools/x",
            "1\n/other",
        ] {
            assert!(parse_devtools_active_port(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn parses_listening_line() {
        let p = parse_devtools_listening_line(
            "DevTools listening on ws://127.0.0.1:53111/devtools/browser/ab-cd\n",
        )
        .unwrap();
        assert_eq!(p.port, 53111);
        assert_eq!(p.browser_ws_path, "/devtools/browser/ab-cd");
        assert!(parse_devtools_listening_line("[123:ERROR] something").is_none());
        assert!(parse_devtools_listening_line("DevTools listening on http://x").is_none());
    }

    #[test]
    fn picks_page_target() {
        let json = r#"[
          {"id":"A","type":"service_worker","url":"https://x/sw.js","webSocketDebuggerUrl":"ws://a"},
          {"id":"B","type":"page","url":"devtools://devtools/bundled/inspector.html","webSocketDebuggerUrl":"ws://b"},
          {"id":"C","type":"page","title":"attached","url":"file:///app/index.html"},
          {"id":"D","type":"page","title":"My App","url":"file:///app/index.html","webSocketDebuggerUrl":"ws://127.0.0.1:1/devtools/page/D"}
        ]"#;
        let t: Vec<CdpTarget> = serde_json::from_str(json).unwrap();
        assert_eq!(pick_page_target(&t).unwrap().id, "D");
        assert!(pick_page_target(&t[..3]).is_none());
    }
}
