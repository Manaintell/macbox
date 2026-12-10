//! A mock Chrome DevTools endpoint on 127.0.0.1:0: `GET /json/list` over HTTP and a CDP
//! WebSocket on the same port, recording every request.

#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

pub type Calls = Arc<Mutex<Vec<(String, Value)>>>;

pub struct MockCdp {
    pub port: u16,
    pub calls: Calls,
    pub ws_connections: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for MockCdp {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl MockCdp {
    pub fn page_ws_url(&self) -> String {
        format!("ws://127.0.0.1:{}/devtools/page/MOCKPAGE", self.port)
    }

    pub fn methods(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(m, _)| m.clone())
            .collect()
    }

    pub fn calls_of(&self, method: &str) -> Vec<Value> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _)| m == method)
            .map(|(_, p)| p.clone())
            .collect()
    }
}

/// A minimal valid PNG header (signature + IHDR) of 1280x800.
pub fn fake_png() -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&1280u32.to_be_bytes());
    png.extend_from_slice(&800u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    png
}

pub fn ax_nodes() -> Value {
    json!([
        {"nodeId":"1","ignored":false,"role":{"type":"internalRole","value":"RootWebArea"},
         "name":{"type":"computedString","value":"Mock App"},"childIds":["2"],"backendDOMNodeId":10},
        {"nodeId":"2","ignored":true,"role":{"type":"role","value":"none"},"parentId":"1","childIds":["3","4"]},
        {"nodeId":"3","ignored":false,"role":{"type":"role","value":"button"},
         "name":{"type":"computedString","value":"Login"},"parentId":"2","childIds":[],"backendDOMNodeId":11},
        {"nodeId":"4","ignored":false,"role":{"type":"role","value":"textbox"},
         "value":{"type":"string","value":"abc"},"parentId":"2","childIds":[],"backendDOMNodeId":12}
    ])
}

pub async fn start() -> MockCdp {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let ws_connections = Arc::new(AtomicUsize::new(0));
    let (c2, w2) = (calls.clone(), ws_connections.clone());
    let task = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let (c, w) = (c2.clone(), w2.clone());
            tokio::spawn(async move {
                let _ = handle(stream, port, c, w).await;
            });
        }
    });
    MockCdp {
        port,
        calls,
        ws_connections,
        task,
    }
}

async fn handle(
    mut stream: TcpStream,
    port: u16,
    calls: Calls,
    conns: Arc<AtomicUsize>,
) -> std::io::Result<()> {
    let mut buf = [0u8; 4096];
    let n = loop {
        let n = stream.peek(&mut buf).await?;
        if n == 0 {
            return Ok(());
        }
        if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") || n == buf.len() {
            break n;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let head = String::from_utf8_lossy(&buf[..n]).to_string();
    if head.starts_with("GET /json") {
        let end = head.find("\r\n\r\n").map(|i| i + 4).unwrap_or(n);
        let mut sink = vec![0u8; end];
        tokio::io::AsyncReadExt::read_exact(&mut stream, &mut sink).await?;
        let body = json!([
            {"id":"SW","type":"service_worker","url":"file:///sw.js","webSocketDebuggerUrl":format!("ws://127.0.0.1:{port}/devtools/page/SW")},
            {"id":"MOCKPAGE","type":"page","title":"Mock App","url":"file:///app/index.html",
             "webSocketDebuggerUrl":format!("ws://127.0.0.1:{port}/devtools/page/MOCKPAGE")}
        ])
        .to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(resp.as_bytes()).await?;
        stream.shutdown().await?;
        return Ok(());
    }
    let ws = tokio_tungstenite::accept_async(stream)
        .await
        .map_err(std::io::Error::other)?;
    conns.fetch_add(1, Ordering::SeqCst);
    let (mut tx, mut rx) = ws.split();
    while let Some(Ok(msg)) = rx.next().await {
        let Message::Text(t) = msg else { continue };
        let v: Value = serde_json::from_str(t.as_str()).unwrap();
        let id = v["id"].as_u64().unwrap();
        let method = v["method"].as_str().unwrap().to_string();
        let params = v.get("params").cloned().unwrap_or(Value::Null);
        calls.lock().unwrap().push((method.clone(), params.clone()));
        let mut events: Vec<Value> = Vec::new();
        let reply = match method.as_str() {
            "Runtime.enable" => {
                events.push(json!({"method":"Runtime.consoleAPICalled","params":{
                    "type":"log","timestamp":1765383660123.0,"executionContextId":1,
                    "args":[{"type":"string","value":"hello from renderer"},{"type":"number","value":7}]}}));
                json!({"id":id,"result":{}})
            }
            "Log.enable" => {
                events.push(json!({"method":"Log.entryAdded","params":{"entry":{
                    "source":"javascript","level":"error","text":"renderer oops","timestamp":1765383660200.0}}}));
                json!({"id":id,"result":{}})
            }
            "Page.captureScreenshot" => {
                json!({"id":id,"result":{"data":base64::engine::general_purpose::STANDARD.encode(fake_png())}})
            }
            "Accessibility.getFullAXTree" => json!({"id":id,"result":{"nodes":ax_nodes()}}),
            "DOM.getBoxModel" => match params["backendNodeId"].as_i64() {
                Some(11) => json!({"id":id,"result":{"model":{
                    "content":[0,0,0,0,0,0,0,0],"padding":[0,0,0,0,0,0,0,0],"margin":[0,0,0,0,0,0,0,0],
                    "border":[100,200,180,200,180,230,100,230],"width":80,"height":30}}}),
                _ => {
                    json!({"id":id,"error":{"code":-32000,"message":"Could not compute box model."}})
                }
            },
            "Input.dispatchMouseEvent" | "Input.insertText" | "Runtime.evaluate" => {
                json!({"id":id,"result":{}})
            }
            "Test.drop" => break,
            "Test.hang" => continue,
            _ => {
                json!({"id":id,"error":{"code":-32601,"message":format!("'{method}' wasn't found")}})
            }
        };
        tx.send(Message::text(reply.to_string()))
            .await
            .map_err(std::io::Error::other)?;
        for e in events {
            tx.send(Message::text(e.to_string()))
                .await
                .map_err(std::io::Error::other)?;
        }
    }
    Ok(())
}

pub fn write_exec(path: &Path, script: &str) -> PathBuf {
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_path_buf()
}

/// A fake Electron app: writes DevToolsActivePort for `port`, prints to stdout/stderr, sleeps.
pub fn fake_app(dir: &Path, port: u16) -> PathBuf {
    write_exec(
        &dir.join("fake-electron"),
        &format!(
            "#!/bin/sh\n\
             for a in \"$@\"; do case \"$a\" in --user-data-dir=*) d=\"${{a#--user-data-dir=}}\";; esac; done\n\
             echo \"args: $*\"\n\
             echo \"display=$DISPLAY\"\n\
             echo \"main warns\" >&2\n\
             printf '%s\\n/devtools/browser/mock\\n' {port} > \"$d/DevToolsActivePort\"\n\
             exec sleep 30\n"
        ),
    )
}
