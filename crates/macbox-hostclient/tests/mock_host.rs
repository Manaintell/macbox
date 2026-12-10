//! Full mock-server tests: an in-process axum server on 127.0.0.1:0 that imitates
//! hosts/macbox-host/API.md and checks the wire rules on every request.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use macbox_core::{Artifact, DeviceBackend, Error, Platform, Point, Rect, Swipe};
use macbox_hostclient::sync::{hex, sha256_file};
use macbox_hostclient::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const TOKEN: &str = "test-token-0123456789-0123456789-abcdef";

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    path: String,
    query: String,
    headers: HeaderMap,
    body: Vec<u8>,
}

#[derive(Default)]
struct State {
    seen: Vec<Seen>,
    violations: Vec<String>,
    /// workspace id -> (path -> bytes)
    files: HashMap<String, BTreeMap<String, Vec<u8>>>,
    workspaces: Vec<String>,
    uploads: usize,
    /// job id -> (log text, status, reads so far)
    jobs: HashMap<String, (String, String, usize)>,
    build_requests: Vec<Value>,
    artifact: Vec<u8>,
    xcode: bool,
    max_upload: u64,
    fail_build: bool,
    corrupt_artifact_sha: bool,
}

type Shared = Arc<Mutex<State>>;

struct Mock {
    url: String,
    state: Shared,
}

impl Mock {
    async fn start() -> Mock {
        let state: Shared = Arc::new(Mutex::new(State {
            xcode: true,
            max_upload: 64 << 20,
            artifact: (0..300_000u32).map(|i| (i * 31 % 251) as u8).collect(),
            ..Default::default()
        }));
        let st = state.clone();
        let app = axum::Router::new().fallback(move |m: Method, u: Uri, h: HeaderMap, b: Bytes| {
            let st = st.clone();
            async move { handle(st, m, u, h, b) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Mock { url, state }
    }

    fn client(&self) -> HostClient {
        HostClient::new(&self.url, TOKEN).unwrap()
    }

    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.state.lock().unwrap())
    }

    fn seen(&self, path_prefix: &str) -> Vec<Seen> {
        self.with(|s| {
            s.seen
                .iter()
                .filter(|r| r.path.starts_with(path_prefix))
                .cloned()
                .collect()
        })
    }

    fn last_json(&self, path: &str) -> Value {
        let r = self
            .seen(path)
            .pop()
            .unwrap_or_else(|| panic!("no request to {path}"));
        serde_json::from_slice(&r.body).unwrap()
    }

    fn assert_clean(&self) {
        let v = self.with(|s| s.violations.clone());
        assert!(v.is_empty(), "wire violations: {v:#?}");
    }
}

fn err(status: u16, code: &str, msg: &str) -> Response {
    (
        StatusCode::from_u16(status).unwrap(),
        [("Content-Type", "application/json")],
        json!({"error": {"code": code, "message": msg, "request_id": "rid-mock"}}).to_string(),
    )
        .into_response()
}

fn ok_json(v: Value) -> Response {
    (
        StatusCode::OK,
        [("Content-Type", "application/json")],
        v.to_string(),
    )
        .into_response()
}

fn status_json(status: u16, v: Value) -> Response {
    (
        StatusCode::from_u16(status).unwrap(),
        [("Content-Type", "application/json")],
        v.to_string(),
    )
        .into_response()
}

fn q(query: &str, key: &str) -> Option<u64> {
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix(&format!("{key}=")))
        .and_then(|v| v.parse().ok())
}

fn session(id: &str, state: &str, saved: bool) -> Value {
    json!({"id": id, "image_id": "img_1", "bundle_path": "/s", "state": state, "cpu_count": 4,
           "memory_bytes": 8589934592u64, "display": {"width_pixels": 1920, "height_pixels": 1080, "pixels_per_inch": 144},
           "mac_address": "2e:5b:91:0c:7a:13", "has_saved_state": saved, "created_at": "t", "updated_at": "t"})
}

fn job(id: &str, kind: &str, status: &str, extra: Value) -> Value {
    let mut j = json!({"id": id, "kind": kind, "status": status, "progress": 0.5, "created_at": "t", "updated_at": "t"});
    for (k, v) in extra.as_object().unwrap() {
        j[k] = v.clone();
    }
    j
}

fn node(role: &str, x: f64, y: f64, w: f64, h: f64, children: Vec<Value>) -> Value {
    let mut n = json!({"role": role, "frame": {"x": x, "y": y, "width": w, "height": h}, "enabled": true, "visible": true});
    if !children.is_empty() {
        n["children"] = json!(children);
    }
    n
}

/// Minimal independent tar reader (ustar + pax `path`), for checking uploads.
fn read_tar(data: &[u8]) -> Result<Vec<(String, Vec<u8>, u32)>, String> {
    let mut out = Vec::new();
    let mut off = 0;
    let mut pax: Option<String> = None;
    while off + 512 <= data.len() {
        let h = &data[off..off + 512];
        if h.iter().all(|&b| b == 0) {
            return Ok(out);
        }
        let stored = u32::from_str_radix(
            std::str::from_utf8(&h[148..154])
                .map_err(|e| e.to_string())?
                .trim(),
            8,
        )
        .map_err(|e| e.to_string())?;
        let sum: u32 = h
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    b as u32
                }
            })
            .sum();
        if sum != stored {
            return Err("checksum".into());
        }
        let field = |r: std::ops::Range<usize>| {
            let s = &h[r];
            String::from_utf8_lossy(&s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())])
                .to_string()
        };
        let size =
            u64::from_str_radix(field(124..136).trim(), 8).map_err(|e| e.to_string())? as usize;
        let mode = u32::from_str_radix(field(100..108).trim(), 8).unwrap_or(0);
        let body = data[off + 512..off + 512 + size].to_vec();
        off += 512 + size.div_ceil(512) * 512;
        match h[156] {
            b'x' => {
                let s = String::from_utf8(body).map_err(|e| e.to_string())?;
                let (_, rec) = s.split_once(' ').ok_or("pax")?;
                pax = Some(
                    rec.trim_end_matches('\n')
                        .strip_prefix("path=")
                        .ok_or("pax key")?
                        .to_string(),
                );
            }
            b'0' => {
                let name = pax.take().unwrap_or_else(|| field(0..100));
                if name.starts_with('/') || name.split('/').any(|c| c == "..") {
                    return Err(format!("unsafe path {name}"));
                }
                out.push((name, body, mode));
            }
            t => return Err(format!("unexpected type {}", t as char)),
        }
    }
    Err("no end-of-archive marker".into())
}

fn handle(st: Shared, m: Method, u: Uri, h: HeaderMap, body: Bytes) -> Response {
    let path = u.path().to_string();
    let query = u.query().unwrap_or("").to_string();
    let mut s = st.lock().unwrap();
    s.seen.push(Seen {
        method: m.to_string(),
        path: path.clone(),
        query: query.clone(),
        headers: h.clone(),
        body: body.to_vec(),
    });

    // ---- wire rules (API.md "Conventions") ----
    let mut v = Vec::new();
    if h.contains_key("origin") || h.contains_key("sec-fetch-site") {
        v.push(format!("{m} {path}: browser header present"));
    }
    if h.contains_key("transfer-encoding") {
        v.push(format!("{m} {path}: chunked body"));
    }
    match h.get("x-request-id").and_then(|x| x.to_str().ok()) {
        Some(id)
            if (1..=128).contains(&id.len())
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c)) => {}
        other => v.push(format!("{m} {path}: bad X-Request-Id {other:?}")),
    }
    let ct = h
        .get("content-type")
        .and_then(|x| x.to_str().ok())
        .unwrap_or("");
    if body.is_empty() && !ct.is_empty() {
        v.push(format!("{m} {path}: Content-Type on empty body"));
    }
    let want_ct = if m == Method::PUT {
        "application/x-tar"
    } else {
        "application/json"
    };
    if !body.is_empty() && ct != want_ct {
        v.push(format!("{m} {path}: Content-Type {ct:?}, want {want_ct}"));
    }
    if path != "/healthz"
        && h.get("authorization").and_then(|x| x.to_str().ok()) != Some(&format!("Bearer {TOKEN}"))
    {
        v.push(format!("{m} {path}: missing/wrong bearer token"));
        s.violations.extend(v);
        let mut r = err(401, "unauthorized", "missing or invalid bearer token");
        r.headers_mut().insert(
            "WWW-Authenticate",
            HeaderValue::from_static("Bearer realm=\"macbox-host\""),
        );
        return r;
    }
    if path == "/healthz" && h.contains_key("authorization") {
        v.push("healthz should not need auth".into());
    }
    s.violations.extend(v);
    let jbody: Value = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&body).unwrap_or(json!(null))
    };

    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let ms = m.as_str();
    match (ms, segs.as_slice()) {
        ("GET", ["healthz"]) => ok_json(json!({"status": "ok", "version": "0.1.0"})),
        ("GET", ["v1", "info"]) => ok_json(json!({
            "api_version": "v1", "host_version": "0.1.0", "os_version": "26.7.1", "arch": "arm64",
            "hardware_model": "Mac16,10", "cpu_count": 10, "physical_memory_bytes": 17179869184u64, "uptime_seconds": 42,
            "virtualization": {"supported": true, "max_vms": 2, "active_vms": 0, "note": "n"},
            "simulator": {"simctl_available": true},
            "permissions": {"accessibility_trusted": true, "screen_recording_granted": false, "hints": ["x"]},
            "workspaces": {"enabled": true, "xcodebuild_available": s.xcode, "max_upload_bytes": s.max_upload, "max_concurrent_builds": 1},
            "unknown_future_field": {"a": 1}
        })),
        // images
        ("GET", ["v1", "images"]) => ok_json(
            json!({"images": [{"id": "img_1", "name": "base", "bundle_path": "/b",
            "status": "ready", "created_at": "t", "managed": false}]}),
        ),
        ("POST", ["v1", "images"]) => status_json(
            201,
            json!({"id": "img_2", "name": jbody["name"], "bundle_path": jbody["path"],
            "status": "ready", "created_at": "t", "managed": false}),
        ),
        ("POST", ["v1", "images", "install"]) => status_json(
            202,
            job(
                "job_i",
                "install_image",
                "running",
                json!({"image_id": "img_3"}),
            ),
        ),
        ("GET", ["v1", "images", "latest-restore-image"]) => {
            ok_json(json!({"url": "https://x/y.ipsw", "build_version": "25A354",
            "os_version": "26.0.0", "supported_on_host": true}))
        }
        ("GET", ["v1", "images", "img_proxy"]) => {
            (StatusCode::BAD_GATEWAY, "upstream exploded").into_response()
        }
        ("GET", ["v1", "images", "img_1"]) => {
            ok_json(json!({"id": "img_1", "name": "base", "bundle_path": "/b",
            "status": "ready", "created_at": "t"}))
        }
        ("DELETE", ["v1", "images", "img_busy"]) => {
            err(409, "image_in_use", "sessions reference it")
        }
        ("DELETE", ["v1", "images", _]) => StatusCode::NO_CONTENT.into_response(),
        // jobs
        ("GET", ["v1", "jobs"]) => {
            ok_json(json!({"jobs": [job("job_i", "install_image", "running", json!({}))]}))
        }
        ("GET", ["v1", "jobs", "job_i"]) => {
            ok_json(job("job_i", "install_image", "running", json!({})))
        }
        ("POST", ["v1", "jobs", "job_i", "cancel"]) => {
            err(409, "invalid_state", "only build jobs can be cancelled")
        }
        ("GET", ["v1", "jobs", id]) => match s.jobs.get(*id) {
            Some((_, status, _)) => {
                let mut extra = json!({"workspace_id": "ws_1", "phase": "done"});
                if status == "succeeded" {
                    extra["artifacts"] = json!(["App.ipa"]);
                } else {
                    extra["error"] =
                        json!("build_failed: xcodebuild archive failed (exit 65); see the job log");
                    extra["exit_code"] = json!(65);
                }
                ok_json(job(id, "build", status, extra))
            }
            None => err(404, "not_found", "job not found"),
        },
        ("GET", ["v1", "jobs", id, "log"]) => {
            let offset = q(&query, "offset").unwrap_or(0) as usize;
            let Some((_, final_status, reads)) = s.jobs.get_mut(*id) else {
                return err(404, "not_found", "no log");
            };
            *reads += 1;
            // Reveal the log in two steps to exercise streaming: first read "running".
            let (log, status) = if *reads == 1 {
                ("** ARCHIVE START **\n".to_string(), "running".to_string())
            } else {
                (
                    "** ARCHIVE START **\nCompileSwift normal arm64\n** ARCHIVE SUCCEEDED **\n"
                        .to_string(),
                    final_status.clone(),
                )
            };
            let start = offset.min(log.len());
            let data = log.as_bytes()[start..].to_vec();
            let mut r = (
                StatusCode::OK,
                [("Content-Type", "text/plain; charset=utf-8")],
                data.clone(),
            )
                .into_response();
            let hh = r.headers_mut();
            hh.insert("X-Macbox-Log-Offset", start.to_string().parse().unwrap());
            hh.insert(
                "X-Macbox-Next-Offset",
                (start + data.len()).to_string().parse().unwrap(),
            );
            hh.insert("X-Macbox-Log-Size", log.len().to_string().parse().unwrap());
            hh.insert("X-Macbox-Job-Status", status.parse().unwrap());
            r
        }
        // sessions
        ("GET", ["v1", "sessions"]) => {
            ok_json(json!({"sessions": [session("ses_1", "stopped", false)]}))
        }
        ("POST", ["v1", "sessions"]) => {
            if jbody.get("image_id").is_none() {
                return err(400, "invalid_json", "missing field 'image_id'");
            }
            status_json(201, session("ses_1", "stopped", false))
        }
        ("GET", ["v1", "sessions", "ses_1"]) => ok_json(session("ses_1", "stopped", false)),
        ("DELETE", ["v1", "sessions", "ses_1"]) => {
            if query == "force=true" {
                StatusCode::NO_CONTENT.into_response()
            } else {
                err(409, "session_active", "use force")
            }
        }
        ("POST", ["v1", "sessions", "ses_1", op]) => {
            let st = match *op {
                "start" | "resume" => "running",
                "pause" => "paused",
                "stop" => "stopped",
                "save-state" => {
                    if jbody["stop_after"] == json!(true) {
                        "stopped"
                    } else {
                        "paused"
                    }
                }
                "restore-state" => {
                    if jbody["resume"] == json!(false) {
                        "paused"
                    } else {
                        "running"
                    }
                }
                _ => return err(404, "not_found", "no route"),
            };
            ok_json(session("ses_1", st, *op == "save-state"))
        }
        // simulator
        ("GET", ["v1", "simulator", "devices"]) => ok_json(json!({"devices": [
            {"udid": "0F4D8F57-0000-0000-0000-000000000001", "name": "iPhone 16 Pro", "state": "Booted",
             "runtime": "com.apple.CoreSimulator.SimRuntime.iOS-18-2", "os_version": "iOS 18.2", "is_available": true},
            {"udid": "0F4D8F57-0000-0000-0000-000000000002", "name": "iPad", "state": "Shutdown",
             "runtime": "com.apple.CoreSimulator.SimRuntime.iOS-18-2", "is_available": true}]})),
        ("POST", ["v1", "simulator", "devices", _, "launch"]) => {
            ok_json(json!({"bundle_id": jbody["bundle_id"], "pid": 4242}))
        }
        ("POST", ["v1", "simulator", "devices", "bad", _]) => {
            err(400, "bad_request", "invalid udid")
        }
        (
            "POST",
            ["v1", "simulator", "devices", _, "boot" | "shutdown" | "install" | "terminate"],
        ) => ok_json(json!({"ok": true})),
        ("GET", ["v1", "simulator", "devices", _, "screenshot"]) => {
            let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            png.extend_from_slice(&1179u32.to_be_bytes());
            png.extend_from_slice(&2556u32.to_be_bytes());
            (StatusCode::OK, [("Content-Type", "image/png")], png).into_response()
        }
        // ui
        ("POST", ["v1", "ui", "tree"]) => ok_json(
            json!({"target": {"pid": 4242, "bundle_id": "com.apple.iphonesimulator", "app_name": "Simulator"},
            "root": node("Application", 0.0, 0.0, 0.0, 0.0, vec![node("Button", 120.0, 170.0, 40.0, 20.0, vec![])]),
            "node_count": 2, "truncated": false}),
        ),
        ("POST", ["v1", "ui", "query"]) => ok_json(
            json!({"target": {"pid": 4242}, "truncated": false, "matches": [
            {"ref": "4242:0.1:Button@1c9a07f2", "subrole": "AXCloseButton", "node": node("Button", 1.0, 2.0, 3.0, 4.0, vec![])}]}),
        ),
        ("POST", ["v1", "ui", "act"]) => {
            if jbody["ref"] == json!("stale") {
                return err(409, "stale_ref", "re-query");
            }
            ok_json(
                json!({"performed": "ax_action", "action": jbody["action"], "node": node("Button", 1.0, 2.0, 3.0, 4.0, vec![])}),
            )
        }
        ("POST", ["v1", "ui", "tap"]) => ok_json(json!({"screen_x": 220.0, "screen_y": 450.0})),
        ("POST", ["v1", "ui", "type" | "key"]) => ok_json(json!({"ok": true})),
        ("POST", ["v1", "ui", "windows"]) => ok_json(
            json!({"windows": [{"window_id": 812, "pid": 4242, "title": "iPhone 16 Pro",
            "frame": {"x": 0, "y": 0, "width": 500, "height": 1000}, "layer": 0, "on_screen": true}]}),
        ),
        ("POST", ["v1", "ui", "device-frame"]) => {
            ok_json(json!({"screen_frame": {"x": 100, "y": 150, "width": 196.5, "height": 426}}))
        }
        ("POST", ["v1", "ui", "screenshot"]) => {
            let mut r = (
                StatusCode::OK,
                [("Content-Type", "image/png")],
                b"\x89PNGfake".to_vec(),
            )
                .into_response();
            r.headers_mut()
                .insert("X-Macbox-Window-Id", "812".parse().unwrap());
            r.headers_mut()
                .insert("X-Macbox-Window-Frame", "10,20,393,852".parse().unwrap());
            r
        }
        // workspaces
        ("POST", ["v1", "workspaces"]) => {
            let id = format!("ws_{}", s.workspaces.len() + 1);
            s.workspaces.push(id.clone());
            s.files.insert(id.clone(), BTreeMap::new());
            status_json(
                201,
                json!({"id": id, "name": jbody.get("name"), "src_path": format!("/host/workspaces/{id}/src"),
                "state": "idle", "created_at": "t", "updated_at": "t"}),
            )
        }
        ("GET", ["v1", "workspaces"]) => ok_json(
            json!({"workspaces": s.workspaces.iter().map(|id| json!({"id": id,
            "src_path": format!("/host/workspaces/{id}/src"), "state": "idle", "created_at": "t", "updated_at": "t"})).collect::<Vec<_>>()}),
        ),
        ("GET", ["v1", "workspaces", id]) => {
            if !s.workspaces.iter().any(|w| w == id) {
                return err(404, "not_found", "workspace not found");
            }
            ok_json(
                json!({"id": id, "src_path": format!("/host/workspaces/{id}/src"), "state": "idle", "created_at": "t", "updated_at": "t"}),
            )
        }
        ("DELETE", ["v1", "workspaces", id]) => {
            s.workspaces.retain(|w| w != id);
            StatusCode::NO_CONTENT.into_response()
        }
        ("POST", ["v1", "workspaces", id, "manifest"]) => {
            let Some(files) = s.files.get_mut(*id) else {
                return err(404, "not_found", "ws");
            };
            let mut missing = vec![];
            let mut unchanged = 0;
            let mut wanted = std::collections::HashSet::new();
            for f in jbody["files"].as_array().unwrap() {
                let p = f["path"].as_str().unwrap().to_string();
                wanted.insert(p.clone());
                match files.get(&p) {
                    Some(b) if hex(&Sha256::digest(b)) == f["sha256"].as_str().unwrap() => {
                        unchanged += 1
                    }
                    _ => missing.push(p),
                }
            }
            let stale: Vec<String> = files
                .keys()
                .filter(|k| !wanted.contains(*k))
                .cloned()
                .collect();
            let mut deleted = 0;
            if jbody["delete_stale"] == json!(true) {
                for k in &stale {
                    files.remove(k);
                    deleted += 1;
                }
            }
            ok_json(
                json!({"missing": missing, "stale": stale, "deleted": deleted, "unchanged": unchanged}),
            )
        }
        ("PUT", ["v1", "workspaces", id, "files"]) => {
            if body.len() as u64 > s.max_upload {
                return err(413, "payload_too_large", "too big");
            }
            let entries = match read_tar(&body) {
                Ok(e) => e,
                Err(e) => return err(400, "invalid_archive", &e),
            };
            s.uploads += 1;
            let n = entries.len();
            let bytes: usize = entries.iter().map(|e| e.1.len()).sum();
            let files = s.files.get_mut(*id).unwrap();
            for (p, b, _) in entries {
                files.insert(p, b);
            }
            ok_json(json!({"files_written": n, "directories_created": 0, "bytes_written": bytes}))
        }
        ("POST", ["v1", "workspaces", id, "build"]) => {
            let proj = jbody["project"]
                .as_str()
                .or(jbody["workspace"].as_str())
                .unwrap_or("");
            if !s
                .files
                .get(*id)
                .map(|f| f.keys().any(|k| k.starts_with(&format!("{proj}/"))))
                .unwrap_or(false)
            {
                return err(
                    400,
                    "bad_request",
                    "project does not exist in the workspace",
                );
            }
            s.build_requests.push(jbody.clone());
            let jid = format!("job_b{}", s.jobs.len() + 1);
            let fail = if s.fail_build { "failed" } else { "succeeded" };
            s.jobs.insert(jid.clone(), (String::new(), fail.into(), 0));
            status_json(
                202,
                job(&jid, "build", "running", json!({"workspace_id": id})),
            )
        }
        ("GET", ["v1", "workspaces", _, "artifacts"]) => {
            let sha = if s.corrupt_artifact_sha {
                "0".repeat(64)
            } else {
                hex(&Sha256::digest(&s.artifact))
            };
            ok_json(json!({"artifacts": [
                {"name": "App.app.zip", "size_bytes": 3, "kind": "app_zip", "sha256": "x", "job_id": "j", "host_path": "/h/App.app.zip", "app_path": "/h/App.app"},
                {"name": "App.ipa", "size_bytes": s.artifact.len(), "kind": "ipa", "sha256": sha, "job_id": "j", "host_path": "/h/App.ipa"}]}))
        }
        ("GET", ["v1", "workspaces", _, "artifacts", "App.ipa"]) => {
            let off = q(&query, "offset").unwrap_or(0) as usize;
            let len = q(&query, "length").unwrap_or(16 << 20) as usize;
            let total = s.artifact.len();
            let data = s.artifact[off.min(total)..(off + len).min(total)].to_vec();
            let mut r = (
                StatusCode::OK,
                [("Content-Type", "application/octet-stream")],
                data,
            )
                .into_response();
            r.headers_mut()
                .insert("X-Macbox-Offset", off.to_string().parse().unwrap());
            r.headers_mut()
                .insert("X-Macbox-Total-Size", total.to_string().parse().unwrap());
            r.headers_mut().insert(
                "X-Macbox-Sha256",
                hex(&Sha256::digest(&s.artifact)).parse().unwrap(),
            );
            r
        }
        _ => err(404, "not_found", &format!("no route for {path}")),
    }
}

// ------------------------------------------------------------------ tests

#[tokio::test]
async fn health_info_and_wire_rules() {
    let m = Mock::start().await;
    let c = m.client();
    assert_eq!(c.healthz().await.unwrap().status, "ok");
    let info = c.info().await.unwrap();
    assert_eq!(info.api_version, "v1");
    assert!(info.simulator.simctl_available);
    assert_eq!(info.workspaces.unwrap().max_upload_bytes, 64 << 20);
    // Each call carries its own request id.
    let ids: Vec<_> = m
        .seen("/")
        .iter()
        .map(|r| r.headers["x-request-id"].clone())
        .collect();
    assert_ne!(ids[0], ids[1]);
    m.assert_clean();
}

#[tokio::test]
async fn errors_carry_code_and_request_id() {
    let m = Mock::start().await;
    let bad = HostClient::new(&m.url, "wrong-token").unwrap();
    let e = bad.info().await.unwrap_err();
    assert_eq!(e.code(), Some("unauthorized"));
    assert_eq!(e.status(), Some(401));
    m.with(|s| s.violations.clear());
    let c = m.client();
    let e = c.delete_image("img_busy").await.unwrap_err();
    match &e {
        HostError::Api {
            status,
            code,
            request_id,
            ..
        } => {
            assert_eq!((*status, code.as_str()), (409, "image_in_use"));
            assert_eq!(request_id.as_deref(), Some("rid-mock"));
        }
        other => panic!("{other:?}"),
    }
    // Non-JSON error bodies still become typed errors.
    let e = c.get_job("nope").await.unwrap_err();
    assert_eq!(e.code(), Some("not_found"));
    let core: Error = e.into();
    assert!(matches!(core, Error::NotFound(_)));
    let unreachable = HostClient::new("http://127.0.0.1:9", TOKEN).unwrap();
    assert!(matches!(
        unreachable.info().await.unwrap_err(),
        HostError::Transport(_)
    ));
    m.assert_clean();
}

#[tokio::test]
async fn non_json_error_body() {
    let m = Mock::start().await;
    // A proxy in front of the host may answer with plain text.
    let e = m.client().get_image("img_proxy").await.unwrap_err();
    assert_eq!(e.code(), Some("http_502"));
    assert!(e.to_string().contains("upstream exploded"));
    m.assert_clean();
}

#[tokio::test]
async fn images_jobs_and_sessions() {
    let m = Mock::start().await;
    let c = m.client();
    assert_eq!(c.list_images().await.unwrap()[0].id, "img_1");
    let img = c
        .register_image(&RegisterImage {
            name: "b".into(),
            path: "/Volumes/vms/b".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(img.bundle_path, "/Volumes/vms/b");
    assert_eq!(
        m.last_json("/v1/images"),
        json!({"name": "b", "path": "/Volumes/vms/b"})
    );
    let j = c
        .install_image(&InstallImage {
            name: "n".into(),
            ipsw_path: "/i.ipsw".into(),
            cpu_count: Some(4),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(j.image_id.as_deref(), Some("img_3"));
    assert_eq!(
        c.latest_restore_image().await.unwrap().build_version,
        "25A354"
    );
    assert_eq!(c.get_image("img_1").await.unwrap().status, "ready");
    c.delete_image("img_9").await.unwrap();
    assert_eq!(c.list_jobs().await.unwrap().len(), 1);
    assert_eq!(
        c.cancel_job("job_i").await.unwrap_err().code(),
        Some("invalid_state")
    );

    let s = c
        .create_session(&CreateSession {
            image_id: "img_1".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(s.state, "stopped");
    assert_eq!(m.last_json("/v1/sessions"), json!({"image_id": "img_1"}));
    assert_eq!(c.list_sessions().await.unwrap().len(), 1);
    assert_eq!(
        c.get_session("ses_1")
            .await
            .unwrap()
            .display
            .pixels_per_inch,
        144
    );
    assert_eq!(c.start_session("ses_1").await.unwrap().state, "running");
    assert_eq!(c.pause_session("ses_1").await.unwrap().state, "paused");
    let saved = c.save_session_state("ses_1", true).await.unwrap();
    assert!(saved.has_saved_state);
    assert_eq!(saved.state, "stopped");
    assert_eq!(
        m.last_json("/v1/sessions/ses_1/save-state"),
        json!({"stop_after": true})
    );
    assert_eq!(
        c.restore_session_state("ses_1", false).await.unwrap().state,
        "paused"
    );
    assert_eq!(c.resume_session("ses_1").await.unwrap().state, "running");
    assert_eq!(
        c.stop_session("ses_1", true).await.unwrap().state,
        "stopped"
    );
    assert_eq!(
        m.last_json("/v1/sessions/ses_1/stop"),
        json!({"force": true})
    );
    assert_eq!(
        c.delete_session("ses_1", false).await.unwrap_err().code(),
        Some("session_active")
    );
    c.delete_session("ses_1", true).await.unwrap();
    // Body-less POSTs (start/pause/resume) carry no Content-Type: checked by assert_clean.
    let start = m.seen("/v1/sessions/ses_1/start").pop().unwrap();
    assert!(start.body.is_empty() && !start.headers.contains_key("content-type"));
    m.assert_clean();
}

#[tokio::test]
async fn simulator_and_ui_routes() {
    let m = Mock::start().await;
    let c = m.client();
    let devs = c.list_devices().await.unwrap();
    assert_eq!(devs.len(), 2);
    assert_eq!(devs[1].os_version, None);
    c.boot_device("booted").await.unwrap();
    c.shutdown_device("booted").await.unwrap();
    c.install_app("booted", "/host/My.app").await.unwrap();
    assert_eq!(
        m.last_json("/v1/simulator/devices/booted/install"),
        json!({"app_path": "/host/My.app"})
    );
    let l = c
        .launch_app(
            "booted",
            "com.example.app",
            &LaunchOptions {
                arguments: vec!["-flag".into()],
                terminate_existing: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(l.pid, Some(4242));
    assert_eq!(
        m.last_json("/v1/simulator/devices/booted/launch"),
        json!({"bundle_id": "com.example.app", "arguments": ["-flag"], "terminate_existing": true})
    );
    c.terminate_app("booted", "com.example.app").await.unwrap();
    assert_eq!(
        c.boot_device("bad").await.unwrap_err().code(),
        Some("bad_request")
    );
    let png = c.device_screenshot("booted").await.unwrap();
    assert!(png.starts_with(b"\x89PNG"));

    let sim = UiTarget::simulator();
    let tree = c.ui_tree(&sim, Some(10), None).await.unwrap();
    assert_eq!(tree.root.children[0].role, "Button");
    assert_eq!(
        m.last_json("/v1/ui/tree"),
        json!({"target": {"kind": "simulator"}, "max_depth": 10})
    );
    let mut qy = UiQuery::new(UiTarget::app("com.apple.TextEdit"));
    qy.name = Some("Log in".into());
    qy.match_mode = Some("contains".into());
    let r = c.ui_query(&qy).await.unwrap();
    assert_eq!(r.matches[0].element_ref, "4242:0.1:Button@1c9a07f2");
    assert_eq!(
        m.last_json("/v1/ui/query"),
        json!({"target": {"kind": "app", "bundle_id": "com.apple.TextEdit"}, "name": "Log in", "match": "contains"})
    );
    assert!(c.ui_query(&UiQuery::new(sim.clone())).await.is_err());
    let a = c
        .ui_act("4242:0.1:Button@1c9a07f2", "press", true)
        .await
        .unwrap();
    assert_eq!(a.performed, "ax_action");
    assert_eq!(
        c.ui_act("stale", "press", true).await.unwrap_err().code(),
        Some("stale_ref")
    );
    let p = c
        .ui_tap(&TapRequest {
            target: sim.clone(),
            x: 10.0,
            y: 20.0,
            space: Some("window".into()),
            screen_frame: None,
            device_size: None,
            click_count: Some(2),
        })
        .await
        .unwrap();
    assert_eq!(p.screen_x, 220.0);
    c.ui_type(&sim, "hello@example.com").await.unwrap();
    c.ui_key(&sim, "return", &["cmd"]).await.unwrap();
    assert_eq!(
        m.last_json("/v1/ui/key"),
        json!({"target": {"kind": "simulator"}, "key": "return", "modifiers": ["cmd"]})
    );
    assert_eq!(c.ui_windows(&sim).await.unwrap()[0].window_id, 812);
    assert_eq!(c.ui_device_frame(&sim).await.unwrap().width, 196.5);
    let shot = c.ui_screenshot(&UiTarget::pid(4242)).await.unwrap();
    assert_eq!(shot.window_id, Some(812));
    assert_eq!(
        shot.frame,
        Some(Rect {
            x: 10.0,
            y: 20.0,
            width: 393.0,
            height: 852.0
        })
    );
    m.assert_clean();
}

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    std::fs::create_dir_all(p.join("App.xcodeproj")).unwrap();
    std::fs::create_dir_all(p.join("Sources")).unwrap();
    std::fs::create_dir_all(p.join(".git")).unwrap();
    std::fs::write(
        p.join("App.xcodeproj/project.pbxproj"),
        "// !$*UTF8*$!\n{}\n",
    )
    .unwrap();
    std::fs::write(p.join(".git/config"), "[core]").unwrap();
    for i in 0..6 {
        std::fs::write(
            p.join(format!("Sources/File{i}.swift")),
            format!("let v{i} = \"{}\"\n", "x".repeat(3000)),
        )
        .unwrap();
    }
    std::fs::write(
        p.join(format!("Sources/{}.swift", "L".repeat(140))),
        "long name",
    )
    .unwrap();
    d
}

#[tokio::test]
async fn release_end_to_end_incremental() {
    let m = Mock::start().await;
    m.with(|s| s.max_upload = 9 * 1024); // forces several tar batches
    let proj = project();
    let out = tempfile::tempdir().unwrap();
    let logs = Arc::new(Mutex::new(String::new()));
    let sink = logs.clone();
    let mut o = ReleaseOptions::new(m.client(), proj.path(), "App");
    o.output_dir = Some(out.path().to_path_buf());
    o.team_id = Some("ABCDE12345".into());
    o.signing_style = Some(SigningStyle::Automatic);
    o.allow_provisioning_updates = true;
    o.build_settings
        .insert("MARKETING_VERSION".into(), "1.2.0".into());
    o.download_chunk = 64 * 1024; // several ranges
    o.on_log = Some(Arc::new(move |t: &str| sink.lock().unwrap().push_str(t)));

    let r = release_with_report(o.clone()).await.unwrap();
    assert_eq!(r.project, "App.xcodeproj");
    assert_eq!(r.sync.files_total, 8);
    assert_eq!(r.sync.files_uploaded, 8);
    assert!(r.sync.batches >= 3, "{:?}", r.sync);
    assert_eq!(r.downloaded.name, "App.ipa");
    assert_eq!(r.artifact.platform, Platform::Ios);
    assert!(r.artifact.signed);
    let got = std::fs::read(&r.artifact.path).unwrap();
    assert_eq!(got, m.with(|s| s.artifact.clone()));
    assert_eq!(sha256_file(&r.artifact.path).unwrap(), r.downloaded.sha256);
    assert!(!out.path().join("App.ipa.part").exists());
    let ranges = m.seen("/v1/workspaces/ws_1/artifacts/App.ipa").len();
    assert_eq!(ranges, 300_000usize.div_ceil(64 * 1024));
    let text = logs.lock().unwrap().clone();
    assert!(
        text.contains("** ARCHIVE START **") && text.contains("** ARCHIVE SUCCEEDED **"),
        "{text}"
    );
    assert!(
        !text.contains("ARCHIVE START **\n** ARCHIVE START"),
        "log bytes must not repeat: {text}"
    );
    // Excluded .git never left the machine; the build request is typed.
    assert!(m.with(|s| s.files["ws_1"].keys().all(|k| !k.starts_with(".git"))));
    assert!(m.with(|s| s.files["ws_1"].contains_key(&format!("Sources/{}.swift", "L".repeat(140)))));
    let b = m.with(|s| s.build_requests[0].clone());
    assert_eq!(
        b,
        json!({"action": "archive", "project": "App.xcodeproj", "scheme": "App", "platform": "ios",
               "export_method": "app-store", "team_id": "ABCDE12345", "signing_style": "automatic",
               "allow_provisioning_updates": true, "build_settings": {"MARKETING_VERSION": "1.2.0"},
               "timeout_seconds": 3600})
    );

    // Second run, same workspace, nothing changed: no uploads.
    let uploads_before = m.with(|s| s.uploads);
    o.workspace_id = Some(r.workspace.id.clone());
    let r2 = release_with_report(o.clone()).await.unwrap();
    assert_eq!(r2.workspace.id, r.workspace.id);
    assert_eq!(
        (r2.sync.files_uploaded, r2.sync.unchanged, r2.sync.batches),
        (0, 8, 0)
    );
    assert_eq!(m.with(|s| s.uploads), uploads_before);

    // Edit one file and delete another: one upload, one stale deletion.
    std::fs::write(proj.path().join("Sources/File0.swift"), "changed").unwrap();
    std::fs::remove_file(proj.path().join("Sources/File1.swift")).unwrap();
    let r3 = release_with_report(o.clone()).await.unwrap();
    assert_eq!((r3.sync.files_uploaded, r3.sync.deleted), (1, 1));
    assert_eq!(
        m.with(|s| s.files["ws_1"]["Sources/File0.swift"].clone()),
        b"changed"
    );

    // A workspace the host forgot is recreated.
    o.workspace_id = Some("ws_gone".into());
    let r4 = release_with_report(o).await.unwrap();
    assert_eq!(r4.workspace.id, "ws_2");
    m.assert_clean();
}

#[tokio::test]
async fn release_failures() {
    let m = Mock::start().await;
    let proj = project();
    // Host without Xcode: fail before uploading anything.
    m.with(|s| s.xcode = false);
    let o = ReleaseOptions::new(m.client(), proj.path(), "App");
    let e = release(o.clone()).await.unwrap_err();
    assert_eq!(e.code(), Some("xcodebuild_unavailable"));
    assert!(m.seen("/v1/workspaces").is_empty());

    // Build fails: the error carries the job id and the log tail.
    m.with(|s| {
        s.xcode = true;
        s.fail_build = true;
    });
    match release(o.clone()).await.unwrap_err() {
        HostError::BuildFailed {
            job_id,
            error,
            log_tail,
        } => {
            assert!(job_id.starts_with("job_b"));
            assert!(error.starts_with("build_failed"));
            assert!(log_tail.contains("ARCHIVE"));
        }
        other => panic!("{other:?}"),
    }

    // Corrupted download is detected and the partial file removed.
    m.with(|s| {
        s.fail_build = false;
        s.corrupt_artifact_sha = true;
    });
    let out = tempfile::tempdir().unwrap();
    let mut o2 = o.clone();
    o2.output_dir = Some(out.path().to_path_buf());
    let e = release(o2).await.unwrap_err().to_string();
    assert!(e.contains("failed verification"), "{e}");
    assert!(std::fs::read_dir(out.path()).unwrap().next().is_none());

    // Ambiguous projects and symlinks escaping the tree are rejected locally.
    std::fs::create_dir_all(proj.path().join("Other.xcodeproj")).unwrap();
    std::fs::write(proj.path().join("Other.xcodeproj/project.pbxproj"), "{}").unwrap();
    assert!(release(o.clone())
        .await
        .unwrap_err()
        .to_string()
        .contains("several top-level"));
    m.assert_clean();
}

#[cfg(unix)]
#[tokio::test]
async fn release_rejects_escaping_symlink() {
    let m = Mock::start().await;
    let proj = project();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("id_rsa"), "secret").unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("id_rsa"),
        proj.path().join("Sources/key"),
    )
    .unwrap();
    let e = release(ReleaseOptions::new(m.client(), proj.path(), "App"))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("points outside the project"), "{e}");
    assert!(
        m.seen("/v1/workspaces").is_empty(),
        "nothing may be uploaded"
    );
}

#[tokio::test]
async fn mac_host_backend() {
    let m = Mock::start().await;
    let b = MacHostBackend::new(m.client(), "0F4D8F57-0000-0000-0000-000000000001")
        .with_window_title("iPhone 16 Pro")
        .with_device_size(393.0, 852.0);
    assert_eq!(b.name(), "mac-host");
    let st = b.status().await.unwrap();
    assert!(st.ready, "{st:?}");
    assert!(st.detail.contains("iPhone 16 Pro"));
    let other = MacHostBackend::new(m.client(), "0F4D8F57-0000-0000-0000-000000000002");
    assert!(!other.status().await.unwrap().ready);
    b.boot().await.unwrap();
    b.launch("com.example.app").await.unwrap();
    b.terminate("com.example.app").await.unwrap();
    let shot = b.screenshot().await.unwrap();
    assert_eq!((shot.width, shot.height), (1179, 2556));

    b.tap(Point { x: 120.0, y: 300.0 }).await.unwrap();
    assert_eq!(
        m.last_json("/v1/ui/tap"),
        json!({"target": {"kind": "simulator", "window_title": "iPhone 16 Pro"}, "x": 120.0, "y": 300.0,
               "space": "device", "device_size": {"width": 393.0, "height": 852.0}})
    );
    // Screen frame (120,170) in a device rect at (100,150) scaled 2x -> device (40,40).
    let tree = b.ui_tree().await.unwrap();
    assert_eq!(
        tree.children[0].frame,
        Rect {
            x: 40.0,
            y: 40.0,
            width: 80.0,
            height: 40.0
        }
    );
    b.type_text("hi").await.unwrap();
    b.press_button("home").await.unwrap();
    assert_eq!(
        m.last_json("/v1/ui/key")["modifiers"],
        json!(["cmd", "shift"])
    );
    assert!(matches!(
        b.press_button("volume-up").await,
        Err(Error::Unsupported { .. })
    ));
    let sw = Swipe {
        from: Point { x: 0.0, y: 0.0 },
        to: Point { x: 1.0, y: 1.0 },
        duration: 0.2,
    };
    assert!(matches!(b.swipe(sw).await, Err(Error::Unsupported { .. })));
    assert!(matches!(
        b.logs(&Default::default()).await,
        Err(Error::Unsupported { .. })
    ));

    // Local .app: staged in a workspace, then installed from its host path.
    let d = tempfile::tempdir().unwrap();
    let app = d.path().join("My.app");
    std::fs::create_dir_all(app.join("Frameworks")).unwrap();
    std::fs::write(app.join("My"), b"\xcf\xfa\xed\xfe binary").unwrap();
    std::fs::write(app.join("Info.plist"), "<plist/>").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(app.join("My"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let art = Artifact {
        path: app.clone(),
        platform: Platform::Ios,
        bundle_id: None,
        signed: false,
    };
    b.install(&art).await.unwrap();
    assert_eq!(
        m.last_json("/v1/simulator/devices/0F4D8F57-0000-0000-0000-000000000001/install"),
        json!({"app_path": "/host/workspaces/ws_1/src/My.app"})
    );
    let files = m.with(|s| s.files["ws_1"].clone());
    assert_eq!(
        files.keys().collect::<Vec<_>>(),
        ["My.app/Info.plist", "My.app/My"]
    );
    // Second install reuses the staging workspace and uploads nothing new.
    let uploads = m.with(|s| s.uploads);
    b.install(&art).await.unwrap();
    assert_eq!(m.with(|s| s.uploads), uploads);
    assert_eq!(m.with(|s| s.workspaces.len()), 1);
    let ipa = Artifact {
        path: d.path().join("x.ipa"),
        platform: Platform::Ios,
        bundle_id: None,
        signed: true,
    };
    assert!(b.install(&ipa).await.is_err());
    b.install_host_path("/host/Other.app").await.unwrap();
    b.shutdown().await.unwrap();
    m.assert_clean();
}

#[tokio::test]
async fn workspace_routes_directly() {
    let m = Mock::start().await;
    let c = m.client();
    let w = c.create_workspace(Some("MyApp")).await.unwrap();
    assert_eq!(m.last_json("/v1/workspaces"), json!({"name": "MyApp"}));
    let w2 = c.create_workspace(None).await.unwrap();
    assert!(m.seen("/v1/workspaces").last().unwrap().body.is_empty());
    assert_eq!(c.list_workspaces().await.unwrap().len(), 2);
    assert_eq!(
        c.get_workspace(&w.id).await.unwrap().src_path,
        "/host/workspaces/ws_1/src"
    );
    let mut tw = sync::TarWriter::new();
    tw.append("A.xcodeproj/project.pbxproj", b"{}", false)
        .unwrap();
    let up = c.upload_tar(&w.id, tw.finish()).await.unwrap();
    assert_eq!(up.files_written, 1);
    let put = m.seen("/v1/workspaces/ws_1/files").pop().unwrap();
    assert_eq!(put.method, "PUT");
    assert_eq!(
        put.headers["content-length"],
        put.body.len().to_string().as_str()
    );
    let job = c
        .start_build(
            &w.id,
            &BuildRequest {
                scheme: "A".into(),
                project: Some("A.xcodeproj".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(job.kind, "build");
    let first = c.job_log(&job.id, 0, 1024, 100).await.unwrap();
    assert_eq!(first.job_status, "running");
    assert!(!first.is_complete());
    let q = m
        .seen(&format!("/v1/jobs/{}/log", job.id))
        .pop()
        .unwrap()
        .query;
    assert_eq!(q, "offset=0&limit=1024&wait_ms=100");
    let arts = c.list_artifacts(&w.id).await.unwrap();
    assert_eq!(arts[0].app_path.as_deref(), Some("/h/App.app"));
    let chunk = c.artifact_chunk(&w.id, "App.ipa", 10, 5).await.unwrap();
    assert_eq!(
        (chunk.offset, chunk.total_size, chunk.data.len()),
        (10, 300_000, 5)
    );
    c.delete_workspace(&w2.id).await.unwrap();
    m.assert_clean();
}
