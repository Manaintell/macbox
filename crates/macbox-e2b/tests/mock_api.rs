//! Wire-shape tests against a mock server on 127.0.0.1:0: every control-plane call
//! and every envd call, checked for method, raw path, query, headers and body, plus
//! an AppReadySession run (prepare -> checkpoint -> restore -> rollback -> cleanup).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Request};
use axum::response::Response;
use base64::Engine as _;
use macbox_e2b::envd::{envelope, EnvelopeDecoder, END_STREAM_FLAG};
use macbox_e2b::{
    AppReadySession, CommandOptions, ConnectionConfig, E2bClient, E2bError, ListSandboxes,
    Metadata, NewSandbox, PrepareSpec, ProjectTag, Secret, SessionOptions, Upload,
};
use serde_json::{json, Value};

const KEY: &str = "e2b_mock_key_must_never_leak_42";
const TOKEN: &str = "envd-token-must-never-leak-77";

#[derive(Debug, Clone)]
struct Rec {
    method: String,
    path: String,
    query: String,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Rec {
    fn h(&self, k: &str) -> &str {
        self.headers
            .get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    }
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    /// Decode the single enveloped Connect request message.
    fn connect_msg(&self) -> Value {
        let mut d = EnvelopeDecoder::default();
        d.push(&self.body);
        let (flags, payload) = d.next_frame().expect("enveloped request");
        assert_eq!(flags, 0);
        assert_eq!(d.pending(), 0);
        serde_json::from_slice(&payload).unwrap()
    }
}

type Handler = Arc<dyn Fn(&Rec) -> Response + Send + Sync>;
type Log = Arc<Mutex<Vec<Rec>>>;

async fn serve(h: Handler) -> (String, Log) {
    let log: Log = Arc::default();
    let log2 = log.clone();
    let app = axum::Router::new().fallback(move |req: Request<Body>| {
        let h = h.clone();
        let log = log2.clone();
        async move {
            let (parts, body) = req.into_parts();
            let body = axum::body::to_bytes(body, 64 << 20).await.unwrap().to_vec();
            let rec = Rec {
                method: parts.method.to_string(),
                path: parts.uri.path().to_string(),
                query: parts.uri.query().unwrap_or("").to_string(),
                headers: parts.headers,
                body,
            };
            let resp = h(&rec);
            log.lock().unwrap().push(rec);
            resp
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), log)
}

fn client(base: &str) -> E2bClient {
    E2bClient::new(Secret::new(KEY), ConnectionConfig::local(base)).unwrap()
}

fn resp(status: u16, body: Value) -> Response {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn empty(status: u16) -> Response {
    Response::builder()
        .status(status)
        .body(Body::empty())
        .unwrap()
}

fn sandbox_json(id: &str) -> Value {
    json!({"sandboxID": id, "templateID": "tmpl", "clientID": "c", "envdVersion": "0.12.1",
           "envdAccessToken": TOKEN, "domain": null})
}

fn ev(v: Value) -> Vec<u8> {
    envelope(0, v.to_string().as_bytes())
}

fn b64(s: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(s)
}

/// A process.Process/Start response stream, split into awkward chunks.
fn process_stream(stdout: &str, stderr: &str, exit: i32) -> Response {
    let mut all = Vec::new();
    all.extend(ev(json!({"event": {"start": {"pid": 42}}})));
    all.extend(ev(json!({"event": {"keepalive": {}}})));
    if !stdout.is_empty() {
        all.extend(ev(json!({"event": {"data": {"stdout": b64(stdout)}}})));
    }
    if !stderr.is_empty() {
        all.extend(ev(json!({"event": {"data": {"stderr": b64(stderr)}}})));
    }
    let end = if exit == 0 {
        json!({"event": {"end": {"exited": true, "status": "exit status 0"}}})
    } else {
        json!({"event": {"end": {"exitCode": exit, "exited": true, "status": format!("exit status {exit}")}}})
    };
    all.extend(ev(end));
    all.extend(envelope(END_STREAM_FLAG, b"{}"));
    let chunks: Vec<Result<Bytes, std::io::Error>> = all
        .chunks(7)
        .map(|c| Ok(Bytes::copy_from_slice(c)))
        .collect();
    Response::builder()
        .status(200)
        .header("content-type", "application/connect+json")
        .body(Body::from_stream(futures_util::stream::iter(chunks)))
        .unwrap()
}

fn assert_api_key(r: &Rec) {
    assert_eq!(r.h("x-api-key"), KEY, "{} {}", r.method, r.path);
}

fn assert_envd_headers(r: &Rec, sandbox: &str) {
    assert_eq!(r.h("x-access-token"), TOKEN);
    assert_eq!(r.h("e2b-sandbox-id"), sandbox);
    assert_eq!(r.h("e2b-sandbox-port"), "49983");
    assert_eq!(r.h("x-api-key"), "", "API key must not go to envd");
}

#[tokio::test]
async fn create_get_kill_timeout_pause_connect() {
    let (base, log) = serve(Arc::new(|r: &Rec| match (r.method.as_str(), r.path.as_str()) {
        ("POST", "/v2/sandboxes") => resp(201, sandbox_json("sb1")),
        ("GET", "/sandboxes/sb1") => resp(
            200,
            json!({"sandboxID":"sb1","templateID":"tmpl","clientID":"c","cpuCount":4,"memoryMB":6144,
                   "diskSizeMB":1,"endAt":"2026-12-10T00:00:00Z","startedAt":"2026-12-10T00:00:00Z",
                   "state":"running","envdVersion":"0.12.1","metadata":{"macbox-tag":"t"},
                   "expiresAt":null,"pausedRetentionSeconds":null}),
        ),
        ("DELETE", "/sandboxes/sb1") => empty(204),
        ("DELETE", "/sandboxes/gone") => resp(404, json!({"code":404,"message":"sandbox not found"})),
        ("POST", "/sandboxes/sb1/timeout") => empty(204),
        ("POST", "/sandboxes/sb1/pause") => empty(204),
        ("POST", "/sandboxes/sb2/pause") => resp(409, json!({"code":409,"message":"already paused"})),
        ("POST", "/v2/sandboxes/sb1/connect") => resp(201, sandbox_json("sb1")),
        _ => resp(500, json!({"code":500,"message":"unexpected"})),
    }))
    .await;
    let c = client(&base);
    let mut md = Metadata::new();
    md.insert("macbox-tag".into(), "t".into());
    let h = c
        .create_sandbox(&NewSandbox::new("tmpl", Duration::from_millis(300_500)).with_metadata(md))
        .await
        .unwrap();
    assert_eq!(h.sandbox_id, "sb1");
    assert_eq!(h.envd_access_token.as_ref().unwrap().expose(), TOKEN);
    let info = c.get_sandbox("sb1").await.unwrap();
    assert_eq!(
        (info.state.as_str(), info.cpu_count, info.memory_mb),
        ("running", 4, 6144)
    );
    assert!(c.kill_sandbox("sb1").await.unwrap());
    assert!(!c.kill_sandbox("gone").await.unwrap());
    c.set_timeout("sb1", Duration::from_millis(60_001))
        .await
        .unwrap();
    assert!(c.pause_sandbox("sb1").await.unwrap());
    assert!(!c.pause_sandbox("sb2").await.unwrap());
    let h2 = c
        .connect_sandbox("sb1", Some(Duration::from_secs(600)))
        .await
        .unwrap();
    assert_eq!(h2.sandbox_id, "sb1");

    let log = log.lock().unwrap();
    for r in log.iter() {
        assert_api_key(r);
    }
    assert_eq!(
        log[0].json(),
        json!({"templateID":"tmpl","timeout":301,"metadata":{"macbox-tag":"t"}})
    );
    assert_eq!(log[0].h("content-type"), "application/json");
    assert_eq!(log[4].json(), json!({"timeout": 61}));
    assert_eq!(log[5].json(), json!({}));
    assert_eq!(log[7].json(), json!({"timeout": 600}));
}

#[tokio::test]
async fn list_sandboxes_paginates_with_metadata_and_state() {
    let (base, log) = serve(Arc::new(|r: &Rec| {
        if r.query.contains("nextToken=p2") {
            resp(200, json!([{"sandboxID":"b","templateID":"t","state":"paused","metadata":{"macbox-tag":"x1"}}]))
        } else {
            Response::builder()
                .status(200)
                .header("x-next-token", "p2")
                .body(Body::from(
                    json!([{"sandboxID":"a","templateID":"t","state":"running","metadata":{"macbox-tag":"x1"}}]).to_string(),
                ))
                .unwrap()
        }
    }))
    .await;
    let c = client(&base);
    let mut md = Metadata::new();
    md.insert("macbox-tag".into(), "x1".into());
    let all = c
        .list_sandboxes(&ListSandboxes {
            metadata: md,
            states: vec!["running".into(), "paused".into()],
            limit: Some(50),
        })
        .await
        .unwrap();
    assert_eq!(
        all.iter()
            .map(|s| s.sandbox_id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].path, "/v2/sandboxes");
    // metadata=macbox-tag%3Dx1, state=running%2Cpaused (form, not exploded)
    assert_eq!(
        log[0].query,
        "metadata=macbox-tag%3Dx1&state=running%2Cpaused&limit=50"
    );
    assert!(log[1].query.ends_with("&nextToken=p2"), "{}", log[1].query);
}

#[tokio::test]
async fn snapshots_create_list_delete_and_fork() {
    let (base, log) = serve(Arc::new(|r: &Rec| match (r.method.as_str(), r.path.as_str()) {
        ("POST", "/sandboxes/sb1/snapshots") => resp(
            201,
            json!({"snapshotID":"team-x/macbox-t1-100-ready:default","names":["team-x/macbox-t1-100-ready:default"]}),
        ),
        ("GET", "/snapshots") if r.query.contains("nextToken=n2") => {
            resp(200, json!([{"snapshotID":"abc:default","names":[]}]))
        }
        ("GET", "/snapshots") => Response::builder()
            .status(200)
            .header("x-next-token", "n2")
            .body(Body::from(
                json!([{"snapshotID":"team-x/macbox-t1-100-ready:default","names":["team-x/macbox-t1-100-ready:default"]}])
                    .to_string(),
            ))
            .unwrap(),
        ("DELETE", "/templates/team-x%2Fmacbox-t1-100-ready%3Adefault") => empty(204),
        ("DELETE", _) => resp(404, json!({"code":404,"message":"no such template"})),
        ("POST", "/sandboxes/sb1/fork") => resp(
            201,
            json!([{"sandbox": sandbox_json("f1")}, {"error": {"code": 429, "message": "rate limited"}}]),
        ),
        _ => resp(500, json!({"code":500,"message":"unexpected"})),
    }))
    .await;
    let c = client(&base);
    let s = c
        .create_snapshot("sb1", Some("macbox-t1-100-ready"))
        .await
        .unwrap();
    assert_eq!(s.snapshot_id, "team-x/macbox-t1-100-ready:default");
    let all = c.list_snapshots(Some("sb1"), None).await.unwrap();
    assert_eq!(all.len(), 2);
    assert!(c.delete_snapshot(&s.snapshot_id).await.unwrap());
    assert!(!c.delete_snapshot("nope:default").await.unwrap());
    let forks = c
        .fork_sandbox("sb1", 2, Some(Duration::from_secs(90)))
        .await
        .unwrap();
    assert_eq!(forks[0].as_ref().unwrap().sandbox_id, "f1");
    assert_eq!(forks[1].as_ref().unwrap_err().message, "rate limited");
    assert!(matches!(
        c.fork_sandbox("sb1", 0, None).await,
        Err(E2bError::Invalid(_))
    ));

    let log = log.lock().unwrap();
    assert_eq!(log[0].json(), json!({"name": "macbox-t1-100-ready"}));
    assert_eq!(log[1].query, "sandboxID=sb1&limit=100");
    assert_eq!(log[2].query, "sandboxID=sb1&limit=100&nextToken=n2");
    assert_eq!(
        log[3].path,
        "/templates/team-x%2Fmacbox-t1-100-ready%3Adefault"
    );
    assert_eq!(log[5].json(), json!({"count": 2, "timeout": 90}));
    for r in log.iter() {
        assert_api_key(r);
    }
}

#[tokio::test]
async fn api_errors_are_typed_and_never_contain_the_key() {
    let (base, _log) = serve(Arc::new(|r: &Rec| match r.path.as_str() {
        "/v2/sandboxes" => resp(
            503,
            json!({"code":503,"error_code":"sandbox_capacity_unavailable","message":"no capacity"}),
        ),
        "/sandboxes/x" => resp(404, json!({"code":404,"message":"sandbox x not found"})),
        _ => Response::builder()
            .status(401)
            .body(Body::from("bad key"))
            .unwrap(),
    }))
    .await;
    let c = client(&base);
    let e = c
        .create_sandbox(&NewSandbox::new("t", Duration::from_secs(5)))
        .await
        .unwrap_err();
    match &e {
        E2bError::Api {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(*status, 503);
            assert_eq!(code.as_deref(), Some("sandbox_capacity_unavailable"));
            assert_eq!(message, "no capacity");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        c.get_sandbox("x").await,
        Err(E2bError::NotFound(_))
    ));
    let e2 = c.list_snapshots(None, None).await.unwrap_err();
    for text in [
        e.to_string(),
        format!("{e:?}"),
        e2.to_string(),
        format!("{e2:?}"),
        format!("{c:?}"),
    ] {
        assert!(!text.contains(KEY), "{text}");
    }
}

#[tokio::test]
async fn envd_process_start_stream() {
    let (base, log) = serve(Arc::new(|r: &Rec| match r.path.as_str() {
        "/process.Process/Start" => {
            let msg = r.connect_msg();
            let cmd = msg["process"]["args"][2].as_str().unwrap_or("").to_string();
            if cmd == "fail-rpc" {
                let mut b = ev(json!({"event": {"start": {"pid": 1}}}));
                b.extend(envelope(
                    END_STREAM_FLAG,
                    json!({"error": {"code": "unavailable", "message": "envd going away"}})
                        .to_string()
                        .as_bytes(),
                ));
                Response::builder().status(200).body(Body::from(b)).unwrap()
            } else if cmd == "proxy-502" {
                Response::builder()
                    .status(502)
                    .body(Body::from("sandbox not found"))
                    .unwrap()
            } else {
                process_stream("hello\nwörld\n", "warn\n", 3)
            }
        }
        _ => empty(404),
    }))
    .await;
    let c = client(&base);
    let h: macbox_e2b::SandboxHandle = serde_json::from_value(sandbox_json("sbE")).unwrap();
    let envd = c.envd(&h);
    let mut seen = Vec::new();
    let mut opts = CommandOptions::with_timeout(Duration::from_secs(5));
    opts.cwd = Some("/tmp".into());
    opts.envs = BTreeMap::from([("A".to_string(), "1".to_string())]);
    let o = envd
        .run_streaming("echo hi", &opts, |c| seen.push(c))
        .await
        .unwrap();
    assert_eq!(o.pid, 42);
    assert_eq!(o.stdout, "hello\nwörld\n");
    assert_eq!(o.stderr, "warn\n");
    assert_eq!(o.exit_code, 3);
    assert_eq!(o.status.as_deref(), Some("exit status 3"));
    assert_eq!(seen.len(), 2);
    assert!(matches!(
        o.clone().check("sbE", "echo hi"),
        Err(E2bError::CommandFailed { exit_code: 3, .. })
    ));

    let e = envd.run("fail-rpc", &opts).await.unwrap_err();
    assert!(
        matches!(&e, E2bError::Envd { code: Some(c), .. } if c == "unavailable"),
        "{e:?}"
    );
    let e = envd.run("proxy-502", &opts).await.unwrap_err();
    assert!(
        matches!(
            &e,
            E2bError::Envd {
                status: Some(502),
                ..
            }
        ),
        "{e:?}"
    );
    assert!(!format!("{e:?}{envd:?}").contains(TOKEN));

    let log = log.lock().unwrap();
    let r = &log[0];
    assert_eq!(r.method, "POST");
    assert_envd_headers(r, "sbE");
    assert_eq!(r.h("content-type"), "application/connect+json");
    assert_eq!(r.h("connect-protocol-version"), "1");
    assert_eq!(r.h("connect-timeout-ms"), "5000");
    assert_eq!(r.h("keepalive-ping-interval"), "50");
    assert_eq!(r.h("authorization"), "Basic dXNlcjo="); // base64("user:")
    assert_eq!(
        r.connect_msg(),
        json!({"process": {"cmd": "/bin/bash", "args": ["-l", "-c", "echo hi"], "envs": {"A": "1"}, "cwd": "/tmp"},
               "stdin": false})
    );
}

#[tokio::test]
async fn envd_stream_without_end_event_is_an_error() {
    let (base, _log) = serve(Arc::new(|_r: &Rec| {
        let mut b = ev(json!({"event": {"start": {"pid": 9}}}));
        b.extend(envelope(END_STREAM_FLAG, b"{}"));
        Response::builder().status(200).body(Body::from(b)).unwrap()
    }))
    .await;
    let c = client(&base);
    let h: macbox_e2b::SandboxHandle = serde_json::from_value(sandbox_json("s")).unwrap();
    let e = c
        .envd(&h)
        .run("x", &CommandOptions::default())
        .await
        .unwrap_err();
    assert!(
        e.to_string().contains("before the process end event"),
        "{e}"
    );
}

#[tokio::test]
async fn envd_command_deadline() {
    let (base, _log) = serve(Arc::new(|_r: &Rec| {
        let first: Vec<Result<Bytes, std::io::Error>> =
            vec![Ok(Bytes::from(ev(json!({"event": {"start": {"pid": 9}}}))))];
        let stream = futures_util::StreamExt::chain(
            futures_util::stream::iter(first),
            futures_util::stream::pending::<Result<Bytes, std::io::Error>>(),
        );
        Response::builder()
            .status(200)
            .body(Body::from_stream(stream))
            .unwrap()
    }))
    .await;
    let c = client(&base);
    let h: macbox_e2b::SandboxHandle = serde_json::from_value(sandbox_json("s")).unwrap();
    let e = c
        .envd(&h)
        .run(
            "sleep 100",
            &CommandOptions::with_timeout(Duration::from_millis(300)),
        )
        .await
        .unwrap_err();
    assert!(matches!(e, E2bError::Timeout { .. }), "{e:?}");
}

#[tokio::test]
async fn envd_files_read_write() {
    let (base, log) = serve(Arc::new(|r: &Rec| {
        match (r.method.as_str(), r.query.as_str()) {
            ("GET", "path=%2Ftmp%2Fa+b.bin&username=user") => Response::builder()
                .status(200)
                .body(Body::from(vec![0u8, 1, 2, 255]))
                .unwrap(),
            ("GET", _) => resp(404, json!({"code":404,"message":"file not found"})),
            ("POST", _) => resp(200, json!([{"name":"x","path":"/tmp/x","type":"file"}])),
            _ => empty(500),
        }
    }))
    .await;
    let c = client(&base);
    let h: macbox_e2b::SandboxHandle = serde_json::from_value(sandbox_json("sbF")).unwrap();
    let envd = c.envd(&h);
    assert_eq!(
        envd.read_file("/tmp/a b.bin", None).await.unwrap(),
        vec![0, 1, 2, 255]
    );
    assert!(matches!(
        envd.read_file("/nope", Some("root")).await,
        Err(E2bError::NotFound(_))
    ));
    let v = envd
        .write_file("/tmp/x", b"\x00data\xff", None)
        .await
        .unwrap();
    assert_eq!(v[0]["path"], "/tmp/x");

    let log = log.lock().unwrap();
    assert_eq!(log[0].path, "/files");
    assert_envd_headers(&log[0], "sbF");
    assert_eq!(log[1].query, "path=%2Fnope&username=root");
    let w = &log[2];
    assert_eq!(w.method, "POST");
    assert_eq!(w.query, "path=%2Ftmp%2Fx&username=user");
    assert_envd_headers(w, "sbF");
    let ct = w.h("content-type").to_string();
    let boundary = ct
        .strip_prefix("multipart/form-data; boundary=")
        .expect(&ct);
    let mut want = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"/tmp/x\"\r\nContent-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    want.extend_from_slice(b"\x00data\xff");
    want.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    assert_eq!(w.body, want);
}

fn opts_no_mcp(tag: &ProjectTag) -> SessionOptions {
    let mut o = SessionOptions::new(tag.clone());
    o.mcp_cmd = None;
    o
}

/// A tiny stateful E2B: sandboxes, snapshots, envd that runs nothing but answers.
#[derive(Default)]
struct World {
    next: u32,
    sandboxes: BTreeMap<String, Value>, // id -> metadata
    snapshots: Vec<String>,             // snapshot ids
    commands: Vec<(String, String)>,    // (sandbox, cmd)
    uploads: Vec<(String, String, usize)>,
}

fn world_handler(w: Arc<Mutex<World>>) -> Handler {
    Arc::new(move |r: &Rec| {
        let mut w = w.lock().unwrap();
        match (r.method.as_str(), r.path.as_str()) {
            ("POST", "/v2/sandboxes") => {
                w.next += 1;
                let id = format!("sb{}", w.next);
                let body = r.json();
                if let Some(t) = body["templateID"].as_str() {
                    if t != "tmpl" && !w.snapshots.iter().any(|s| s == t) {
                        return resp(404, json!({"code":404,"message":"template not found"}));
                    }
                }
                w.sandboxes.insert(id.clone(), body["metadata"].clone());
                resp(201, sandbox_json(&id))
            }
            ("GET", "/v2/sandboxes") => {
                let rows: Vec<Value> = w
                    .sandboxes
                    .iter()
                    .map(|(id, md)| json!({"sandboxID": id, "templateID":"tmpl", "state":"running", "metadata": md}))
                    .collect();
                resp(200, Value::Array(rows))
            }
            ("DELETE", p) if p.starts_with("/sandboxes/") => {
                let id = p.trim_start_matches("/sandboxes/").to_string();
                if w.sandboxes.remove(&id).is_some() {
                    empty(204)
                } else {
                    resp(404, json!({"code":404,"message":"not found"}))
                }
            }
            ("POST", p) if p.ends_with("/snapshots") => {
                let name = r.json()["name"].as_str().unwrap().to_string();
                let id = format!("team-x/{name}:default");
                w.snapshots.push(id.clone());
                resp(201, json!({"snapshotID": id, "names": [id]}))
            }
            ("GET", "/snapshots") => {
                let mut rows: Vec<Value> = w
                    .snapshots
                    .iter()
                    .map(|s| json!({"snapshotID": s, "names": [s]}))
                    .collect();
                rows.push(
                    json!({"snapshotID": "team-x/macbox-othertag-1-ready:default", "names": []}),
                );
                rows.push(
                    json!({"snapshotID": "team-x/macbox-notes-snap-17:default", "names": []}),
                );
                resp(200, Value::Array(rows))
            }
            ("DELETE", p) if p.starts_with("/templates/") => {
                let id = urlencoding::decode(p.trim_start_matches("/templates/"))
                    .unwrap()
                    .into_owned();
                let before = w.snapshots.len();
                w.snapshots.retain(|s| *s != id);
                if w.snapshots.len() < before {
                    empty(204)
                } else {
                    resp(404, json!({"code":404,"message":"not found"}))
                }
            }
            ("GET", "/files") => resp(
                200,
                json!({"macbox":"0.1.0","app":"Demo.app","created":1,"tag":"unit1","name":"ready","source_sandbox":"sb1"}),
            ),
            ("POST", "/files") => {
                w.uploads
                    .push((r.h("e2b-sandbox-id").into(), r.query.clone(), r.body.len()));
                resp(200, json!([{"name":"f","path":"/f","type":"file"}]))
            }
            ("POST", "/process.Process/Start") => {
                let sb = r.h("e2b-sandbox-id").to_string();
                if !w.sandboxes.contains_key(&sb) {
                    return Response::builder()
                        .status(502)
                        .body(Body::from("no sandbox"))
                        .unwrap();
                }
                let cmd = r.connect_msg()["process"]["args"][2]
                    .as_str()
                    .unwrap()
                    .to_string();
                w.commands.push((sb, cmd.clone()));
                if cmd.contains("WINDOW") {
                    process_stream("WINDOW_ID=0x200004\n", "", 0)
                } else {
                    process_stream("", "", 0)
                }
            }
            _ => resp(
                500,
                json!({"code":500,"message": format!("unexpected {} {}", r.method, r.path)}),
            ),
        }
    })
}

#[tokio::test]
async fn app_ready_session_flow() {
    let world = Arc::new(Mutex::new(World::default()));
    let (base, _log) = serve(world_handler(world.clone())).await;
    let c = client(&base);

    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("Demo.app");
    std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
    std::fs::write(bundle.join("Contents/MacOS/Demo"), b"\xcf\xfa\xed\xfe").unwrap();
    std::fs::write(dir.path().join("tool.sh"), b"echo hi").unwrap();

    let tag = ProjectTag::new("unit1").unwrap();
    let mut spec = PrepareSpec::new("tmpl", Some(bundle), "echo WINDOW_ID=1");
    spec.uploads = vec![Upload::new(
        dir.path().join("tool.sh"),
        "/home/user/mb/tool.sh",
    )];
    spec.setup = vec!["echo setup".into()];
    spec.ready_cmd = Some("check-window".into());
    spec.settle = Duration::ZERO;
    let (mut s, prep) = AppReadySession::prepare(c.clone(), opts_no_mcp(&tag), spec)
        .await
        .unwrap();
    assert_eq!(prep.sandbox_id, "sb1");
    assert_eq!(prep.setup_ms.len(), 1);

    let cp = s.checkpoint("ready").await.unwrap();
    assert!(
        cp.snapshot_name.starts_with("macbox-unit1-"),
        "{}",
        cp.snapshot_name
    );
    assert!(cp.snapshot_name.ends_with("-ready"));
    let r1 = s.restore("ready").await.unwrap();
    assert_eq!(
        (r1.sandbox_id.as_str(), r1.previous_sandbox_id.as_str()),
        ("sb2", "sb1")
    );
    assert_eq!(r1.verified, Some(true));
    assert!(r1.previous_killed);
    let r2 = s.rollback().await.unwrap();
    assert_eq!(
        (r2.sandbox_id.as_str(), r2.previous_sandbox_id.as_str()),
        ("sb3", "sb2")
    );
    assert_eq!(s.sandbox_id(), "sb3");

    // A fresh process finds the checkpoint by tag + name.
    let found = AppReadySession::find_checkpoint(&c, &tag, "ready")
        .await
        .unwrap();
    assert_eq!(found.snapshot_id, cp.snapshot_id);
    assert!(matches!(
        AppReadySession::find_checkpoint(&c, &tag, "other").await,
        Err(E2bError::NotFound(_))
    ));

    {
        let w = world.lock().unwrap();
        assert_eq!(w.sandboxes.len(), 1, "previous sandboxes killed on restore");
        let md = &w.sandboxes["sb3"];
        assert_eq!(md["macbox-tag"], "unit1");
        assert_eq!(md["macbox-checkpoint"], "ready");
        assert_eq!(md["macbox-app"], "Demo.app");
        // uploads: tool.sh tar, Demo.app tar, checkpoint.json
        assert_eq!(w.uploads.len(), 3);
        assert!(w.uploads[2].1.contains("checkpoint.json"));
        let cmds: Vec<&str> = w.commands.iter().map(|(_, c)| c.as_str()).collect();
        assert!(cmds
            .iter()
            .any(|c| c.contains("tar -xf") && c.contains("-C /home/user/mb")));
        assert!(cmds.contains(&"echo setup"));
        assert!(cmds.contains(&"echo WINDOW_ID=1"));
        assert!(cmds.iter().filter(|c| **c == "check-window").count() >= 4);
    }

    // A fresh process restores by tag + name and reads the metadata from inside.
    let (s2, r3) = AppReadySession::from_checkpoint(
        c.clone(),
        opts_no_mcp(&tag),
        "ready",
        Some("check-window".into()),
    )
    .await
    .unwrap();
    assert_eq!(r3.verified, Some(true));
    assert_eq!(s2.sandbox_id(), "sb4");
    assert_eq!(
        world.lock().unwrap().sandboxes["sb4"]["macbox-checkpoint"],
        "ready"
    );

    // Cleanup touches only this tag: the foreign snapshots stay.
    let rep = AppReadySession::cleanup(&c, &tag, Duration::ZERO)
        .await
        .unwrap();
    let mut killed = rep.sandboxes_killed.clone();
    killed.sort();
    assert_eq!(killed, vec!["sb3".to_string(), "sb4".to_string()]);
    assert_eq!(rep.snapshots_deleted.len(), 1);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let w = world.lock().unwrap();
    assert!(w.sandboxes.is_empty());
    assert!(w.snapshots.is_empty());
}

#[tokio::test]
async fn cleanup_respects_ttl() {
    let world = Arc::new(Mutex::new(World::default()));
    let (base, _log) = serve(world_handler(world.clone())).await;
    let c = client(&base);
    let tag = ProjectTag::new("ttl1").unwrap();
    {
        let mut w = world.lock().unwrap();
        w.sandboxes.insert(
            "old".into(),
            json!({"macbox-tag":"ttl1","macbox-created":"1000"}),
        );
        w.sandboxes.insert("new".into(), json!({"macbox-tag":"ttl1","macbox-created": macbox_e2b::names::now_unix().to_string()}));
        w.sandboxes.insert(
            "other".into(),
            json!({"macbox-tag":"zzz","macbox-created":"1000"}),
        );
        w.snapshots
            .push("team-x/macbox-ttl1-1000-ready:default".into());
        w.snapshots.push(format!(
            "team-x/macbox-ttl1-{}-ready:default",
            macbox_e2b::names::now_unix()
        ));
    }
    let rep = AppReadySession::cleanup(&c, &tag, Duration::from_secs(3600))
        .await
        .unwrap();
    assert_eq!(rep.sandboxes_killed, vec!["old".to_string()]);
    assert_eq!(
        rep.snapshots_deleted,
        vec!["macbox-ttl1-1000-ready".to_string()]
    );
    assert_eq!((rep.kept_sandboxes, rep.kept_snapshots), (1, 1));
    let w = world.lock().unwrap();
    assert!(
        w.sandboxes.contains_key("other"),
        "other tags are never touched"
    );
}

#[tokio::test]
async fn failed_prepare_kills_its_sandbox() {
    let world = Arc::new(Mutex::new(World::default()));
    let inner = world_handler(world.clone());
    let (base, _log) = serve(Arc::new(move |r: &Rec| {
        if r.path == "/process.Process/Start" && r.connect_msg()["process"]["args"][2] == "launch" {
            return process_stream("", "boom\n", 1);
        }
        inner(r)
    }))
    .await;
    let c = client(&base);
    let mut spec = PrepareSpec::new("tmpl", None, "launch");
    spec.settle = Duration::ZERO;
    let e = AppReadySession::prepare(c, SessionOptions::new(ProjectTag::new("f1").unwrap()), spec)
        .await
        .unwrap_err();
    assert!(
        matches!(&e, E2bError::CommandFailed { exit_code: 1, tail, .. } if tail.contains("boom")),
        "{e:?}"
    );
    assert!(world.lock().unwrap().sandboxes.is_empty());
}

/// A fake `macbox mcp` behind envd: Start/Connect open a stream that stays open;
/// SendInput lines are answered on that stream; SendSignal ends it.
#[derive(Default)]
struct FakeMcp {
    tx: Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>,
    starts: u32,
    connects: u32,
}

fn open_stream(f: &mut FakeMcp, pid: u32) -> Response {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    tx.send(ev(json!({"event": {"start": {"pid": pid}}})))
        .unwrap();
    f.tx = Some(tx);
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv()
            .await
            .map(|b| (Ok::<Bytes, std::io::Error>(Bytes::from(b)), rx))
    });
    Response::builder()
        .status(200)
        .body(Body::from_stream(stream))
        .unwrap()
}

fn fake_mcp_handler(f: Arc<Mutex<FakeMcp>>) -> Handler {
    Arc::new(move |r: &Rec| {
        let mut f = f.lock().unwrap();
        match r.path.as_str() {
            "/process.Process/Start" => {
                assert_eq!(r.connect_msg()["stdin"], true);
                f.starts += 1;
                open_stream(&mut f, 77)
            }
            "/process.Process/Connect" => {
                assert_eq!(r.connect_msg(), json!({"process": {"pid": 77}}));
                f.connects += 1;
                open_stream(&mut f, 77)
            }
            "/process.Process/SendInput" => {
                let body = r.json();
                assert_eq!(body["process"]["pid"], 77);
                let line = base64::engine::general_purpose::STANDARD
                    .decode(body["input"]["stdin"].as_str().unwrap())
                    .unwrap();
                assert_eq!(*line.last().unwrap(), b'\n');
                let req: Value = serde_json::from_slice(&line).unwrap();
                if let Some(id) = req.get("id") {
                    let result = match req["method"].as_str().unwrap() {
                        "tools/call" => json!({"content": [{"type": "text",
                            "text": format!("did {}", req["params"]["name"].as_str().unwrap())}]}),
                        _ => json!({}),
                    };
                    let out = format!(
                        "{}\n",
                        json!({"jsonrpc": "2.0", "id": id, "result": result})
                    );
                    // Split the response line over two stdout events.
                    let (a, b) = out.split_at(out.len() / 2);
                    if let Some(tx) = &f.tx {
                        let _ = tx.send(ev(json!({"event": {"data": {"stdout": b64(a)}}})));
                        let _ = tx.send(ev(json!({"event": {"data": {"stdout": b64(b)}}})));
                    }
                }
                resp(200, json!({}))
            }
            "/process.Process/SendSignal" => {
                assert_eq!(
                    r.json(),
                    json!({"process": {"pid": 77}, "signal": "SIGNAL_SIGKILL"})
                );
                if let Some(tx) = f.tx.take() {
                    let _ = tx.send(ev(
                        json!({"event": {"end": {"exitCode": -1, "exited": true}}}),
                    ));
                }
                resp(200, json!({}))
            }
            _ => empty(404),
        }
    })
}

#[tokio::test]
async fn mcp_session_over_one_stream() {
    let fake = Arc::new(Mutex::new(FakeMcp::default()));
    let (base, log) = serve(fake_mcp_handler(fake.clone())).await;
    let c = client(&base);
    let h: macbox_e2b::SandboxHandle = serde_json::from_value(sandbox_json("sbM")).unwrap();
    let mut m = macbox_e2b::McpSession::start(c.envd(&h), "exec macbox mcp")
        .await
        .unwrap();
    assert_eq!(m.pid(), 77);
    let r = m.call_tool("screenshot", json!({})).await.unwrap();
    assert_eq!(r.text(), "did screenshot");
    assert!(!r.is_error);

    // Connection drops (as across a snapshot): the channel notices, reattach uses Connect.
    fake.lock().unwrap().tx = None;
    for _ in 0..50 {
        if !m.is_alive() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!m.is_alive());
    assert!(m.call_tool("tap", json!({"x": 1, "y": 2})).await.is_err());
    assert!(
        m.reattach(c.envd(&h)).await.unwrap(),
        "re-attached, not restarted"
    );
    assert_eq!(
        m.call_tool("tap", json!({"x": 1, "y": 2}))
            .await
            .unwrap()
            .text(),
        "did tap"
    );
    m.close().await.unwrap();

    let f = fake.lock().unwrap();
    assert_eq!((f.starts, f.connects), (1, 1));
    let log = log.lock().unwrap();
    let si: Vec<&Rec> = log
        .iter()
        .filter(|r| r.path.ends_with("/SendInput"))
        .collect();
    // initialize, initialized, screenshot, ping, tap
    assert_eq!(si.len(), 5);
    for r in &si {
        assert_eq!(r.h("content-type"), "application/json");
        assert_eq!(r.h("connect-protocol-version"), "1");
        assert_envd_headers(r, "sbM");
    }
    let start = log.iter().find(|r| r.path.ends_with("/Start")).unwrap();
    assert_eq!(
        start.h("connect-timeout-ms"),
        "",
        "long-lived stream has no deadline"
    );
    assert_eq!(start.h("authorization"), "Basic dXNlcjo=");
}

#[tokio::test]
async fn stdin_stream_frames() {
    let (base, log) = serve(Arc::new(|r: &Rec| match r.path.as_str() {
        "/process.Process/StreamInput" => Response::builder()
            .status(200)
            .body(Body::from(envelope(END_STREAM_FLAG, b"{}")))
            .unwrap(),
        _ => empty(404),
    }))
    .await;
    let c = client(&base);
    let h: macbox_e2b::SandboxHandle = serde_json::from_value(sandbox_json("sbS")).unwrap();
    let si = c.envd(&h).stream_stdin(5).await.unwrap();
    si.send(b"a\n").unwrap();
    si.send(b"b\n").unwrap();
    si.close().await.unwrap();
    let log = log.lock().unwrap();
    let r = &log[0];
    assert_eq!(r.h("content-type"), "application/connect+json");
    assert_envd_headers(r, "sbS");
    let mut d = EnvelopeDecoder::default();
    d.push(&r.body);
    let mut frames = Vec::new();
    while let Some((f, p)) = d.next_frame() {
        assert_eq!(f, 0);
        frames.push(serde_json::from_slice::<Value>(&p).unwrap());
    }
    assert_eq!(
        frames,
        vec![
            json!({"start": {"process": {"pid": 5}}}),
            json!({"data": {"input": {"stdin": b64("a\n")}}}),
            json!({"data": {"input": {"stdin": b64("b\n")}}}),
        ]
    );
}
