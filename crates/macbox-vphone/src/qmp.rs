//! QEMU Machine Protocol client (line-delimited JSON over a unix socket).
//!
//! Mirrors vphone-linux `tools/qmp.py`: read the greeting, send `qmp_capabilities`, then one
//! command at a time, skipping asynchronous `event` lines until a `return` or `error`.
//! QMP serves one client at a time, so callers should connect, do their work and drop.
//!
//! Pointer input uses QEMU's absolute pointer, which drives the guest's usb-touchscreen.
//! Its coordinates are **display pixels on a fixed 1290x2796 grid** (whatever `GFX_RES` is),
//! scaled to 0..=32767 — unlike vphoned's `input.tap`, which takes screen points.

use std::path::Path;
use std::time::Duration;

use macbox_core::{Error, Result};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// Width of the pointer grid in pixels (vphone-linux tools/qmp.py:16).
pub const GRID_WIDTH: f64 = 1290.0;
/// Height of the pointer grid in pixels (vphone-linux tools/qmp.py:16).
pub const GRID_HEIGHT: f64 = 2796.0;
/// Maximum absolute-axis value of QEMU's input layer.
pub const ABS_MAX: f64 = 32767.0;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LINE: usize = 16 * 1024 * 1024;

/// `screendump` output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreendumpFormat {
    /// PNG; needs a QEMU built with libpng (vphone-linux's `qmp.py shot` uses it).
    Png,
    /// Binary PPM (P6), QEMU's default.
    Ppm,
}

impl ScreendumpFormat {
    fn as_str(self) -> &'static str {
        match self {
            ScreendumpFormat::Png => "png",
            ScreendumpFormat::Ppm => "ppm",
        }
    }
}

/// Convert a pixel coordinate on the 1290x2796 grid to QEMU's absolute axis value.
/// Truncates like `int(x / W * 32767)` in qmp.py; clamps to the valid range.
pub fn abs_axis(pixel: f64, extent: f64) -> i64 {
    let v = (pixel / extent * ABS_MAX).trunc();
    if v.is_nan() {
        return 0;
    }
    v.clamp(0.0, ABS_MAX) as i64
}

/// Convert screen points (e.g. 430x932) to pixels on the 1290x2796 pointer grid.
pub fn points_to_grid(x: f64, y: f64, screen_width_pts: f64, screen_height_pts: f64) -> (f64, f64) {
    (
        x / screen_width_pts * GRID_WIDTH,
        y / screen_height_pts * GRID_HEIGHT,
    )
}

fn abs_events(x: f64, y: f64) -> Vec<Value> {
    vec![
        json!({"type": "abs", "data": {"axis": "x", "value": abs_axis(x, GRID_WIDTH)}}),
        json!({"type": "abs", "data": {"axis": "y", "value": abs_axis(y, GRID_HEIGHT)}}),
    ]
}

fn btn_event(button: &str, down: bool) -> Value {
    json!({"type": "btn", "data": {"down": down, "button": button}})
}

/// A QMP session over any byte stream.
pub struct QmpClient<S> {
    stream: BufReader<S>,
    timeout: Duration,
    /// The greeting's `QMP` object (version, capabilities).
    pub greeting: Value,
}

impl QmpClient<tokio::net::UnixStream> {
    /// Connect to QEMU's `-qmp unix:<path>,server,nowait` socket and negotiate capabilities.
    pub async fn connect(path: &Path) -> Result<Self> {
        let stream = tokio::time::timeout(DEFAULT_TIMEOUT, tokio::net::UnixStream::connect(path))
            .await
            .map_err(|_| {
                Error::Timeout(
                    DEFAULT_TIMEOUT,
                    format!("connecting to QMP {}", path.display()),
                )
            })?
            .map_err(|e| {
                Error::protocol(format!(
                    "cannot connect to QMP socket {}: {e}",
                    path.display()
                ))
            })?;
        Self::handshake(stream).await
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> QmpClient<S> {
    /// Read the greeting and send `qmp_capabilities`.
    pub async fn handshake(stream: S) -> Result<Self> {
        let mut c = QmpClient {
            stream: BufReader::new(stream),
            timeout: DEFAULT_TIMEOUT,
            greeting: Value::Null,
        };
        let greeting = tokio::time::timeout(c.timeout, c.read_message())
            .await
            .map_err(|_| Error::Timeout(c.timeout, "waiting for the QMP greeting".into()))??;
        if greeting.get("QMP").is_none() {
            return Err(Error::protocol(format!(
                "unexpected QMP greeting: {greeting}"
            )));
        }
        c.greeting = greeting;
        c.execute("qmp_capabilities", None).await?;
        Ok(c)
    }

    /// Set the per-command timeout (default 30 s).
    pub fn set_timeout(&mut self, t: Duration) {
        self.timeout = t;
    }

    async fn read_message(&mut self) -> Result<Value> {
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = (&mut self.stream)
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut line)
                .await?;
            if n == 0 {
                return Err(Error::protocol("QMP connection closed"));
            }
            let text = String::from_utf8_lossy(&line);
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            return serde_json::from_str(text)
                .map_err(|e| Error::protocol(format!("bad QMP message {text:?}: {e}")));
        }
    }

    /// Run a command and return its `return` value. QMP `error`s become [`Error::Protocol`].
    pub async fn execute(&mut self, command: &str, arguments: Option<Value>) -> Result<Value> {
        let mut msg = json!({ "execute": command });
        if let Some(a) = arguments {
            msg["arguments"] = a;
        }
        let mut line = serde_json::to_vec(&msg)?;
        line.push(b'\n');
        let timeout = self.timeout;
        let fut = async {
            self.stream.get_mut().write_all(&line).await?;
            self.stream.get_mut().flush().await?;
            loop {
                let reply = self.read_message().await?;
                if let Some(r) = reply.get("return") {
                    return Ok(r.clone());
                }
                if let Some(e) = reply.get("error") {
                    let class = e.get("class").and_then(Value::as_str).unwrap_or("Error");
                    let desc = e.get("desc").and_then(Value::as_str).unwrap_or("");
                    return Err(Error::protocol(format!(
                        "QMP {command} failed: {class}: {desc}"
                    )));
                }
                // Asynchronous events ({"event": ...}) are skipped.
            }
        };
        tokio::time::timeout(timeout, fut)
            .await
            .map_err(|_| Error::Timeout(timeout, format!("QMP {command}")))?
    }

    /// `human-monitor-command`; returns the HMP output text.
    pub async fn human_monitor_command(&mut self, command_line: &str) -> Result<String> {
        let r = self
            .execute(
                "human-monitor-command",
                Some(json!({ "command-line": command_line })),
            )
            .await?;
        Ok(r.as_str().unwrap_or_default().to_string())
    }

    /// HMP `savevm <name>`. HMP reports failures as output text, which becomes an error.
    /// Untested against vphone-linux: apple-gfx / SEP / vsock may not support migration.
    pub async fn savevm(&mut self, name: &str) -> Result<()> {
        self.hmp_checked("savevm", name).await
    }

    /// HMP `loadvm <name>`.
    pub async fn loadvm(&mut self, name: &str) -> Result<()> {
        self.hmp_checked("loadvm", name).await
    }

    async fn hmp_checked(&mut self, verb: &str, name: &str) -> Result<()> {
        validate_snapshot_name(name)?;
        let out = self
            .human_monitor_command(&format!("{verb} {name}"))
            .await?;
        let out = out.trim();
        if out.is_empty() {
            Ok(())
        } else {
            Err(Error::protocol(format!("{verb} {name}: {out}")))
        }
    }

    /// `screendump` the display to `path` (a path QEMU can write) in `format`.
    pub async fn screendump(&mut self, path: &Path, format: ScreendumpFormat) -> Result<()> {
        let filename = path
            .to_str()
            .ok_or_else(|| Error::Config(format!("non-UTF-8 path {}", path.display())))?;
        self.execute(
            "screendump",
            Some(json!({ "filename": filename, "format": format.as_str() })),
        )
        .await
        .map(drop)
    }

    /// `input-send-event` with the given events.
    pub async fn send_events(&mut self, events: Vec<Value>) -> Result<()> {
        self.execute("input-send-event", Some(json!({ "events": events })))
            .await
            .map(drop)
    }

    /// Tap at pixel (`x`,`y`) on the 1290x2796 grid: move, 50 ms, press, 120 ms, release.
    pub async fn tap_px(&mut self, x: f64, y: f64) -> Result<()> {
        self.send_events(abs_events(x, y)).await?;
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.send_events(vec![btn_event("left", true)]).await?;
        tokio::time::sleep(Duration::from_millis(120)).await;
        self.send_events(vec![btn_event("left", false)]).await
    }

    /// Drag from (`x0`,`y0`) to (`x1`,`y1`) in grid pixels: `steps` moves over `duration`
    /// (qmp.py defaults: 300 ms, 20 steps).
    pub async fn swipe_px(
        &mut self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        duration: Duration,
        steps: u32,
    ) -> Result<()> {
        let steps = steps.max(1);
        self.send_events(abs_events(x0, y0)).await?;
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.send_events(vec![btn_event("left", true)]).await?;
        let pause = duration / steps;
        for i in 1..=steps {
            let t = f64::from(i) / f64::from(steps);
            self.send_events(abs_events(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t))
                .await?;
            tokio::time::sleep(pause).await;
        }
        self.send_events(vec![btn_event("left", false)]).await
    }

    /// Home: a middle click, which the usb-touchscreen turns into Cmd+H.
    pub async fn home(&mut self) -> Result<()> {
        self.send_events(vec![btn_event("middle", true)]).await?;
        tokio::time::sleep(Duration::from_millis(100)).await;
        self.send_events(vec![btn_event("middle", false)]).await
    }

    /// Press and release one QEMU qcode key (e.g. `ret`, `spc`, `a`).
    pub async fn send_key(&mut self, qcode: &str) -> Result<()> {
        self.execute(
            "send-key",
            Some(json!({ "keys": [{"type": "qcode", "data": qcode}] })),
        )
        .await
        .map(drop)
    }

    /// Send several keys one at a time, 300 ms apart (qmp.py `key`).
    pub async fn send_keys(&mut self, qcodes: &[&str]) -> Result<()> {
        for (i, k) in qcodes.iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            self.send_key(k).await?;
        }
        Ok(())
    }
}

/// Snapshot names go into an HMP command line: reject empty names and whitespace.
pub fn validate_snapshot_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\'')
    {
        return Err(Error::Config(format!("invalid snapshot name {name:?}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, DuplexStream};

    #[test]
    fn grid_scaling_truncates() {
        assert_eq!(abs_axis(645.0, GRID_WIDTH), 16383);
        assert_eq!(abs_axis(1290.0, GRID_WIDTH), 32767);
        assert_eq!(abs_axis(0.0, GRID_WIDTH), 0);
        assert_eq!(abs_axis(1398.0, GRID_HEIGHT), 16383);
        assert_eq!(abs_axis(-5.0, GRID_WIDTH), 0);
        assert_eq!(abs_axis(5000.0, GRID_WIDTH), 32767);
        assert_eq!(points_to_grid(215.0, 466.0, 430.0, 932.0), (645.0, 1398.0));
    }

    #[test]
    fn snapshot_names() {
        assert!(validate_snapshot_name("macbox-ready").is_ok());
        assert!(validate_snapshot_name("").is_err());
        assert!(validate_snapshot_name("a b").is_err());
        assert!(validate_snapshot_name("a\nb").is_err());
    }

    /// Fake QEMU: sends the greeting, then answers each command line via `reply`,
    /// returning every command it received.
    fn fake(
        reply: impl Fn(&Value) -> Vec<String> + Send + 'static,
    ) -> (DuplexStream, tokio::task::JoinHandle<Vec<Value>>) {
        let (client, server) = tokio::io::duplex(1 << 16);
        let task = tokio::spawn(async move {
            let (r, mut w) = tokio::io::split(server);
            let mut r = BufReader::new(r);
            w.write_all(
                b"{\"QMP\": {\"version\": {\"qemu\": {\"major\": 9}}, \"capabilities\": []}}\r\n",
            )
            .await
            .unwrap();
            let mut seen = Vec::new();
            let mut line = String::new();
            loop {
                line.clear();
                if r.read_line(&mut line).await.unwrap() == 0 {
                    return seen;
                }
                let v: Value = serde_json::from_str(&line).unwrap();
                for out in reply(&v) {
                    w.write_all(out.as_bytes()).await.unwrap();
                    w.write_all(b"\r\n").await.unwrap();
                }
                seen.push(v);
            }
        });
        (client, task)
    }

    fn ok_with_event(_: &Value) -> Vec<String> {
        vec![
            r#"{"event":"RESUME","timestamp":{"seconds":1,"microseconds":2}}"#.into(),
            r#"{"return":{}}"#.into(),
        ]
    }

    #[tokio::test]
    async fn handshake_execute_and_input() {
        let (stream, task) = fake(ok_with_event);
        let mut q = QmpClient::handshake(stream).await.unwrap();
        assert_eq!(q.greeting["QMP"]["version"]["qemu"]["major"], 9);
        q.tap_px(645.0, 2796.0).await.unwrap();
        q.screendump(Path::new("/x/shot.ppm"), ScreendumpFormat::Ppm)
            .await
            .unwrap();
        q.home().await.unwrap();
        q.send_keys(&["ret", "spc"]).await.unwrap();
        q.swipe_px(0.0, 0.0, 1290.0, 2796.0, Duration::from_millis(20), 2)
            .await
            .unwrap();
        drop(q);
        let seen = task.await.unwrap();
        assert_eq!(seen[0], json!({"execute":"qmp_capabilities"}));
        assert_eq!(
            seen[1],
            json!({"execute":"input-send-event","arguments":{"events":[
                {"type":"abs","data":{"axis":"x","value":16383}},
                {"type":"abs","data":{"axis":"y","value":32767}}]}})
        );
        assert_eq!(
            seen[2],
            json!({"execute":"input-send-event","arguments":{"events":[{"type":"btn","data":{"down":true,"button":"left"}}]}})
        );
        assert_eq!(
            seen[3],
            json!({"execute":"input-send-event","arguments":{"events":[{"type":"btn","data":{"down":false,"button":"left"}}]}})
        );
        assert_eq!(
            seen[4],
            json!({"execute":"screendump","arguments":{"filename":"/x/shot.ppm","format":"ppm"}})
        );
        assert_eq!(
            seen[5]["arguments"]["events"][0]["data"]["button"],
            "middle"
        );
        assert_eq!(
            seen[7],
            json!({"execute":"send-key","arguments":{"keys":[{"type":"qcode","data":"ret"}]}})
        );
        assert_eq!(seen[8]["arguments"]["keys"][0]["data"], "spc");
        // swipe: start move, press, 2 moves, release.
        assert_eq!(seen.len(), 9 + 5);
        assert_eq!(seen[12]["arguments"]["events"][0]["data"]["value"], 32767);
        assert_eq!(seen[13]["arguments"]["events"][0]["data"]["down"], false);
    }

    #[tokio::test]
    async fn errors_and_hmp() {
        let (stream, task) = fake(|v| {
            let cmd = v["execute"].as_str().unwrap_or_default();
            let line = match cmd {
                "qmp_capabilities" => r#"{"return":{}}"#.to_string(),
                "human-monitor-command" => {
                    let cl = v["arguments"]["command-line"].as_str().unwrap();
                    if cl == "savevm good" {
                        r#"{"return":""}"#.to_string()
                    } else {
                        r#"{"return":"Error: Device 'root-pci' is writable but does not support snapshots\r\n"}"#
                            .to_string()
                    }
                }
                _ => r#"{"error":{"class":"GenericError","desc":"nope"}}"#.to_string(),
            };
            vec![line]
        });
        let mut q = QmpClient::handshake(stream).await.unwrap();
        q.savevm("good").await.unwrap();
        let e = q.loadvm("bad").await.unwrap_err();
        assert!(e.to_string().contains("does not support snapshots"), "{e}");
        assert!(q.savevm("has space").await.is_err());
        let e = q.execute("stop", None).await.unwrap_err();
        assert!(e.to_string().contains("GenericError: nope"), "{e}");
        drop(q);
        let seen = task.await.unwrap();
        assert_eq!(seen[1]["arguments"]["command-line"], "savevm good");
        assert_eq!(seen[2]["arguments"]["command-line"], "loadvm bad");
        assert_eq!(seen.len(), 4, "invalid names are never sent");
    }

    #[tokio::test]
    async fn bad_greeting_and_timeout() {
        let (client, mut server) = tokio::io::duplex(1024);
        server.write_all(b"{\"hello\":1}\n").await.unwrap();
        assert!(QmpClient::handshake(client).await.is_err());

        let (client, mut server) = tokio::io::duplex(1024);
        server
            .write_all(b"{\"QMP\":{}}\n{\"return\":{}}\n")
            .await
            .unwrap();
        let mut q = QmpClient::handshake(client).await.unwrap();
        q.set_timeout(Duration::from_millis(100));
        let mut buf = [0u8; 64];
        let _ = server.read(&mut buf).await.unwrap();
        assert!(matches!(
            q.execute("query-status", None).await,
            Err(Error::Timeout(..))
        ));
    }

    #[tokio::test]
    async fn connect_over_unix_socket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("qmp.sock");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            s.write_all(b"{\"QMP\":{}}\n").await.unwrap();
            let mut r = BufReader::new(s);
            let mut line = String::new();
            r.read_line(&mut line).await.unwrap();
            r.get_mut().write_all(b"{\"return\":{}}\n").await.unwrap();
            line.clear();
            r.read_line(&mut line).await.unwrap();
            r.get_mut()
                .write_all(b"{\"return\":{\"status\":\"running\"}}\n")
                .await
                .unwrap();
        });
        let mut q = QmpClient::connect(&path).await.unwrap();
        assert_eq!(
            q.execute("query-status", None).await.unwrap()["status"],
            "running"
        );
        assert!(QmpClient::connect(&dir.path().join("nope.sock"))
            .await
            .is_err());
    }
}
