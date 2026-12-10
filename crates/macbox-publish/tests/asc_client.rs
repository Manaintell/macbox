//! Mock-server tests for `macbox_publish::asc`. Every request the client sends is recorded and
//! asserted against the request shapes in Apple's OpenAPI spec 4.6.1 (see
//! docs/research/publish-asc-upload.md). The signing key is generated at test time.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use base64::Engine as _;
use macbox_publish::asc::*;
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use p256::pkcs8::{EncodePrivateKey as _, LineEnding};
use serde_json::{json, Value};

const NOW: u64 = 1_796_904_000; // 2026-12-10T12:00:00Z
const KEY_ID: &str = "TESTKEY123";
const ISSUER: &str = "11111111-2222-3333-4444-555555555555";

// ------------------------------------------------------------------------------------------
// Mock server
// ------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Rec {
    method: String,
    path: String,
    query: Option<String>,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Rec {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    fn key(&self) -> String {
        format!("{} {}", self.method, self.path)
    }
    fn target(&self) -> String {
        match &self.query {
            Some(q) => format!("{} {}?{}", self.method, self.path, q),
            None => format!("{} {}", self.method, self.path),
        }
    }
}

struct Reply {
    status: u16,
    body: Option<Value>,
    headers: Vec<(&'static str, String)>,
}

fn ok(body: Value) -> Reply {
    Reply {
        status: 200,
        body: Some(body),
        headers: vec![],
    }
}
fn created(body: Value) -> Reply {
    Reply {
        status: 201,
        body: Some(body),
        headers: vec![],
    }
}
fn no_content() -> Reply {
    Reply {
        status: 204,
        body: None,
        headers: vec![],
    }
}
fn status(code: u16) -> Reply {
    Reply {
        status: code,
        body: None,
        headers: vec![],
    }
}
fn apple_error(code: u16, err_code: &str, title: &str, detail: &str) -> Reply {
    Reply {
        status: code,
        body: Some(
            json!({"errors": [{"id": "e1", "status": code.to_string(), "code": err_code, "title": title, "detail": detail}]}),
        ),
        headers: vec![],
    }
}

type Handler = Arc<dyn Fn(&Rec, usize, &str) -> Reply + Send + Sync>;

struct Mock {
    base: String,
    log: Arc<Mutex<Vec<Rec>>>,
}

impl Mock {
    fn requests(&self) -> Vec<Rec> {
        self.log.lock().unwrap().clone()
    }
    fn api_requests(&self) -> Vec<Rec> {
        self.requests()
            .into_iter()
            .filter(|r| r.path.starts_with("/v1/"))
            .collect()
    }
    fn count(&self, key: &str) -> usize {
        self.requests().iter().filter(|r| r.key() == key).count()
    }
}

/// Start a mock on 127.0.0.1:0. The handler gets the request, how many earlier requests had
/// the same `METHOD path`, and the server's base URL (for presigned URLs).
async fn start(handler: impl Fn(&Rec, usize, &str) -> Reply + Send + Sync + 'static) -> Mock {
    let handler: Handler = Arc::new(handler);
    let log: Arc<Mutex<Vec<Rec>>> = Arc::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let (l2, b2) = (log.clone(), base.clone());
    let app = Router::new().fallback(
        move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let (log, handler, base) = (l2.clone(), handler.clone(), b2.clone());
            async move {
                let rec = Rec {
                    method: method.to_string(),
                    path: uri.path().to_string(),
                    query: uri.query().map(str::to_string),
                    headers,
                    body: body.to_vec(),
                };
                let n = {
                    let mut l = log.lock().unwrap();
                    let n = l.iter().filter(|r| r.key() == rec.key()).count();
                    l.push(rec.clone());
                    n
                };
                let reply = handler(&rec, n, &base);
                let mut resp: Response = match reply.body {
                    Some(b) => {
                        (StatusCode::from_u16(reply.status).unwrap(), axum::Json(b)).into_response()
                    }
                    None => StatusCode::from_u16(reply.status).unwrap().into_response(),
                };
                for (k, v) in reply.headers {
                    resp.headers_mut().insert(k, v.parse().unwrap());
                }
                resp
            }
        },
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Mock { base, log }
}

// ------------------------------------------------------------------------------------------
// Keys and client
// ------------------------------------------------------------------------------------------

fn test_key() -> (String, VerifyingKey) {
    let sk = SigningKey::random(&mut rand_core::OsRng);
    let pem = sk.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
    (pem, *sk.verifying_key())
}

fn test_config() -> AscConfig {
    AscConfig {
        retry: RetryPolicy {
            max_attempts: 4,
            initial_backoff: Duration::from_millis(1),
            max_backoff: Duration::from_millis(5),
            unauthorized_retries: 2,
        },
        poll: PollPolicy {
            initial_interval: Duration::from_millis(1),
            factor: 1.5,
            max_interval: Duration::from_millis(3),
            timeout: Duration::from_secs(3),
        },
        upload: UploadOptions {
            max_concurrent_parts: 2,
            ..UploadOptions::default()
        },
        clock: Arc::new(|| NOW),
        ..AscConfig::default()
    }
}

fn client(mock: &Mock) -> (AscClient, VerifyingKey) {
    client_with(mock, test_config())
}

fn client_with(mock: &Mock, cfg: AscConfig) -> (AscClient, VerifyingKey) {
    let (pem, vk) = test_key();
    let auth = AscAuth::team_key(KEY_ID, ISSUER, &pem).unwrap();
    (
        AscClient::with_config(auth, mock.base.clone(), cfg).unwrap(),
        vk,
    )
}

fn b64d(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s)
        .unwrap()
}

/// Decode and verify a JWT; returns (header, payload).
fn verify_jwt(token: &str, vk: &VerifyingKey) -> (Value, Value) {
    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3, "JWT must have 3 parts");
    let sig = Signature::from_slice(&b64d(parts[2])).expect("64-byte raw R||S signature");
    vk.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig)
        .expect("ES256 signature verifies");
    (
        serde_json::from_slice(&b64d(parts[0])).unwrap(),
        serde_json::from_slice(&b64d(parts[1])).unwrap(),
    )
}

fn assert_api_auth(r: &Rec, vk: &VerifyingKey) {
    let auth = r
        .headers
        .get("authorization")
        .unwrap_or_else(|| panic!("{} has no Authorization", r.target()));
    let tok = auth
        .to_str()
        .unwrap()
        .strip_prefix("Bearer ")
        .expect("Bearer token");
    let (h, p) = verify_jwt(tok, vk);
    assert_eq!(h, json!({"alg": "ES256", "kid": KEY_ID, "typ": "JWT"}));
    assert_eq!(p["iss"], ISSUER);
    assert_eq!(p["aud"], "appstoreconnect-v1");
    assert!(p.get("scope").is_none(), "no scope on API tokens");
    let lifetime = p["exp"].as_u64().unwrap() - p["iat"].as_u64().unwrap();
    assert!(
        lifetime <= 1200,
        "lifetime {lifetime}s exceeds Apple's 20 min"
    );
    if r.method != "GET" {
        assert_eq!(
            r.headers.get("content-type").unwrap(),
            "application/json",
            "{}",
            r.target()
        );
    }
}

fn write_ipa(bytes: &[u8]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("MyApp.ipa"), bytes).unwrap();
    dir
}

fn op(base: &str, part: u64, offset: u64, length: u64, expiration: &str, tag: &str) -> Value {
    json!({
        "method": "PUT",
        "url": format!("{base}/upload/part{part}{tag}?X-Amz-Signature=supersecret{part}&Expires=1"),
        "length": length,
        "offset": offset,
        "partNumber": part,
        "expiration": expiration,
        "requestHeaders": [
            {"name": "Content-Type", "value": "application/octet-stream"},
            {"name": "x-apple-part", "value": format!("p{part}")}
        ]
    })
}

fn upload_file_doc(base: &str, state: &str, ops: Vec<Value>) -> Value {
    json!({"data": {"type": "buildUploadFiles", "id": "FILE1", "attributes": {
        "assetType": "ASSET", "fileName": "MyApp.ipa", "fileSize": 25, "uti": "com.apple.ipa",
        "assetDeliveryState": {"state": state, "errors": [], "warnings": []},
        "uploadOperations": ops
    }}, "links": {"self": format!("{base}/v1/buildUploadFiles/FILE1")}})
}

fn spec(dir: &tempfile::TempDir) -> BuildUploadSpec {
    BuildUploadSpec {
        ipa_path: dir.path().join("MyApp.ipa"),
        app: AppSelector::BundleId("com.example.app".into()),
        platform: Platform::Ios,
        cf_bundle_short_version_string: "1.2.0".into(),
        cf_bundle_version: "42".into(),
    }
}

const FAR: &str = "2026-12-17T12:00:00.000Z";
const IPA: &[u8] = b"0123456789abcdefghijKLMNO"; // 25 bytes

// ------------------------------------------------------------------------------------------
// JWT / auth
// ------------------------------------------------------------------------------------------

#[test]
fn jwt_team_key_claims_and_signature() {
    let (pem, vk) = test_key();
    let auth = AscAuth::team_key(KEY_ID, ISSUER, &pem).unwrap();
    let tok = auth.mint_token(NOW, DEFAULT_TOKEN_LIFETIME).unwrap();
    let (h, p) = verify_jwt(&tok, &vk);
    assert_eq!(h, json!({"alg": "ES256", "kid": KEY_ID, "typ": "JWT"}));
    assert_eq!(
        p,
        json!({"iss": ISSUER, "iat": NOW, "exp": NOW + 19 * 60, "aud": "appstoreconnect-v1"})
    );
    // Deterministic (RFC 6979) signing: same inputs, same token.
    assert_eq!(tok, auth.mint_token(NOW, DEFAULT_TOKEN_LIFETIME).unwrap());
    // Apple rejects > 20 minutes.
    assert!(auth.mint_token(NOW, Duration::from_secs(1201)).is_err());
    assert!(auth.mint_token(NOW, Duration::from_secs(1200)).is_ok());
}

#[test]
fn jwt_individual_key_uses_sub_user() {
    let (pem, vk) = test_key();
    let auth = AscAuth::individual_key(KEY_ID, &pem).unwrap();
    let (_, p) = verify_jwt(
        &auth.mint_token(NOW, Duration::from_secs(600)).unwrap(),
        &vk,
    );
    assert_eq!(
        p,
        json!({"sub": "user", "iat": NOW, "exp": NOW + 600, "aud": "appstoreconnect-v1"})
    );
}

#[test]
fn auth_from_lookup_and_redaction() {
    let (pem, _) = test_key();
    let dir = tempfile::tempdir().unwrap();
    let key_path = dir.path().join("AuthKey_TESTKEY123.p8");
    std::fs::write(&key_path, &pem).unwrap();
    let kp = key_path.to_string_lossy().to_string();
    let auth = AscAuth::from_lookup(|k| match k {
        ENV_KEY_ID => Some(KEY_ID.into()),
        ENV_ISSUER_ID => Some(ISSUER.into()),
        ENV_KEY_PATH => Some(kp.clone()),
        _ => None,
    })
    .unwrap();
    assert_eq!(auth.key_id(), KEY_ID);
    assert_eq!(auth.issuer_id(), Some(ISSUER));
    let dbg = format!("{auth:?}");
    assert!(
        dbg.contains("<redacted>") && !dbg.contains("PRIVATE KEY"),
        "{dbg}"
    );
    let body: String = pem.lines().nth(1).unwrap().to_string();
    assert!(!dbg.contains(&body));

    // Inline PEM, no issuer => individual key.
    let auth = AscAuth::from_lookup(|k| match k {
        ENV_KEY_ID => Some(KEY_ID.into()),
        ENV_KEY_P8 => Some(pem.clone()),
        _ => None,
    })
    .unwrap();
    assert_eq!(auth.issuer_id(), None);

    // Missing key material: clear config error.
    let err = AscAuth::from_lookup(|k| (k == ENV_KEY_ID).then(|| KEY_ID.to_string())).unwrap_err();
    assert!(err.to_string().contains(ENV_KEY_PATH), "{err}");
    // Garbage key: error does not echo the input.
    let err = AscAuth::team_key(
        KEY_ID,
        ISSUER,
        "-----BEGIN PRIVATE KEY-----\nTOPSECRETJUNK\n-----END PRIVATE KEY-----",
    )
    .unwrap_err();
    assert!(!err.to_string().contains("TOPSECRETJUNK"));
    let core: macbox_core::Error = err.into();
    assert!(matches!(core, macbox_core::Error::Config(_)));
}

// ------------------------------------------------------------------------------------------
// Upload flow
// ------------------------------------------------------------------------------------------

fn happy_upload_handler(rec: &Rec, n: usize, base: &str) -> Reply {
    match rec.key().as_str() {
        "GET /v1/apps" => ok(json!({"data": [
            {"type": "apps", "id": "999", "attributes": {"bundleId": "com.example.app.other"}},
            {"type": "apps", "id": "123", "attributes": {"bundleId": "com.example.app"}}
        ]})),
        "GET /v1/apps/123/buildUploads" => ok(json!({"data": [
            // Neither a FAILED record nor an AWAITING_UPLOAD leftover of an interrupted run
            // may block the upload.
            {"type": "buildUploads", "id": "OLD", "attributes": {"cfBundleShortVersionString": "1.2.0", "cfBundleVersion": "42", "state": {"state": "FAILED"}}},
            {"type": "buildUploads", "id": "STALE", "attributes": {"cfBundleShortVersionString": "1.2.0", "cfBundleVersion": "42", "state": {"state": "AWAITING_UPLOAD"}}}
        ]})),
        "POST /v1/buildUploads" => created(
            json!({"data": {"type": "buildUploads", "id": "BU1", "attributes": {"state": {"state": "AWAITING_UPLOAD"}}}}),
        ),
        "POST /v1/buildUploadFiles" => created(upload_file_doc(
            base,
            "AWAITING_UPLOAD",
            vec![
                op(base, 1, 0, 10, FAR, ""),
                op(base, 2, 10, 10, FAR, ""),
                op(base, 3, 20, 5, FAR, ""),
            ],
        )),
        // Part 2 fails twice with 5xx before succeeding.
        "PUT /upload/part2" if n < 2 => status(503),
        k if k.starts_with("PUT /upload/") => Reply {
            status: 200,
            body: None,
            headers: vec![("etag", "\"abc\"".into())],
        },
        "PATCH /v1/buildUploadFiles/FILE1" => ok(upload_file_doc(base, "UPLOAD_COMPLETE", vec![])),
        _ => status(404),
    }
}

#[tokio::test]
async fn upload_build_full_flow_exact_requests() {
    let mock = start(happy_upload_handler).await;
    let (c, vk) = client(&mock);
    let dir = write_ipa(IPA);
    let r = c.upload_build(&spec(&dir)).await.unwrap();
    assert_eq!(
        r,
        BuildRef {
            app_id: "123".into(),
            build_upload_id: "BU1".into(),
            build_upload_file_id: "FILE1".into()
        }
    );

    let api = mock.api_requests();
    let targets: Vec<String> = api.iter().map(Rec::target).collect();
    assert_eq!(
        targets,
        vec![
            "GET /v1/apps?filter[bundleId]=com.example.app",
            "GET /v1/apps/123/buildUploads?filter[cfBundleShortVersionString]=1.2.0&filter[cfBundleVersion]=42&filter[platform]=IOS",
            "POST /v1/buildUploads",
            "POST /v1/buildUploadFiles",
            "PATCH /v1/buildUploadFiles/FILE1",
        ]
    );
    for r in &api {
        assert_api_auth(r, &vk);
    }
    // spec BuildUploadCreateRequest
    assert_eq!(
        api[2].json(),
        json!({"data": {"type": "buildUploads",
            "attributes": {"cfBundleShortVersionString": "1.2.0", "cfBundleVersion": "42", "platform": "IOS"},
            "relationships": {"app": {"data": {"type": "apps", "id": "123"}}}}})
    );
    // spec BuildUploadFileCreateRequest
    assert_eq!(
        api[3].json(),
        json!({"data": {"type": "buildUploadFiles",
            "attributes": {"assetType": "ASSET", "fileName": "MyApp.ipa", "fileSize": 25, "uti": "com.apple.ipa"},
            "relationships": {"buildUpload": {"data": {"type": "buildUploads", "id": "BU1"}}}}})
    );
    // spec BuildUploadFileUpdateRequest: uploaded only, no checksums by default.
    assert_eq!(
        api[4].json(),
        json!({"data": {"type": "buildUploadFiles", "id": "FILE1", "attributes": {"uploaded": true}}})
    );

    // Parts: exact bytes, Apple's headers, no JWT; part 2 retried after two 503s.
    let puts: Vec<Rec> = mock
        .requests()
        .into_iter()
        .filter(|r| r.method == "PUT")
        .collect();
    assert_eq!(puts.len(), 5);
    for p in &puts {
        assert!(
            p.headers.get("authorization").is_none(),
            "presigned PUT must not carry a JWT"
        );
        assert_eq!(
            p.headers.get("content-type").unwrap(),
            "application/octet-stream"
        );
        let (part, range) = match p.path.as_str() {
            "/upload/part1" => ("p1", 0..10),
            "/upload/part2" => ("p2", 10..20),
            "/upload/part3" => ("p3", 20..25),
            other => panic!("unexpected {other}"),
        };
        assert_eq!(p.headers.get("x-apple-part").unwrap(), part);
        assert_eq!(p.body, IPA[range].to_vec());
        assert!(p.query.as_deref().unwrap().contains("X-Amz-Signature"));
    }
    assert_eq!(mock.count("PUT /upload/part2"), 3);
    assert_eq!(mock.count("PUT /upload/part1"), 1);
    // Commit happens after every part.
    let all = mock.requests();
    let commit_idx = all.iter().position(|r| r.method == "PATCH").unwrap();
    assert!(all.iter().skip(commit_idx).all(|r| r.method != "PUT"));
}

#[tokio::test]
async fn upload_with_opt_in_sha256_checksum() {
    let mock = start(happy_upload_handler).await;
    let mut cfg = test_config();
    cfg.upload.send_sha256_checksum = true;
    cfg.upload.precheck_duplicates = false;
    let (c, _) = client_with(&mock, cfg);
    let dir = write_ipa(IPA);
    let mut s = spec(&dir);
    s.app = AppSelector::Id("123".into());
    c.upload_build(&s).await.unwrap();
    let api = mock.api_requests();
    assert_eq!(
        api[0].target(),
        "POST /v1/buildUploads",
        "no lookups when app id given and precheck off"
    );
    use sha2::Digest as _;
    let hex: String = sha2::Sha256::digest(IPA)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let commit = api.iter().find(|r| r.method == "PATCH").unwrap().json();
    assert_eq!(
        commit,
        json!({"data": {"type": "buildUploadFiles", "id": "FILE1", "attributes": {"uploaded": true,
            "sourceFileChecksums": {"file": {"hash": hex, "algorithm": "SHA_256"}}}}})
    );
}

#[tokio::test]
async fn duplicate_build_number_is_refused_before_creating() {
    let mock = start(|rec: &Rec, _n, base: &str| match rec.key().as_str() {
        "GET /v1/apps/123/buildUploads" => ok(json!({"data": [
            {"type": "buildUploads", "id": "BU0", "attributes": {"cfBundleShortVersionString": "1.2.0", "cfBundleVersion": "42", "state": {"state": "COMPLETE"}}}
        ]})),
        _ => happy_upload_handler(rec, 0, base),
    })
    .await;
    let (c, _) = client(&mock);
    let dir = write_ipa(IPA);
    let mut s = spec(&dir);
    s.app = AppSelector::Id("123".into());
    let err = c.upload_build(&s).await.unwrap_err();
    assert!(
        matches!(&err, AscError::DuplicateBuild { existing_id, .. } if existing_id == "BU0"),
        "{err}"
    );
    assert_eq!(mock.count("POST /v1/buildUploads"), 0);
}

#[tokio::test]
async fn operations_with_gap_are_rejected_before_any_put() {
    let mock = start(|rec: &Rec, n, base: &str| match rec.key().as_str() {
        "POST /v1/buildUploadFiles" => created(upload_file_doc(
            base,
            "AWAITING_UPLOAD",
            vec![op(base, 1, 0, 10, FAR, ""), op(base, 2, 12, 13, FAR, "")],
        )),
        _ => happy_upload_handler(rec, n, base),
    })
    .await;
    let (c, _) = client(&mock);
    let dir = write_ipa(IPA);
    let err = c.upload_build(&spec(&dir)).await.unwrap_err();
    assert!(
        err.to_string().contains("expected offset 10, got 12"),
        "{err}"
    );
    assert!(mock
        .requests()
        .iter()
        .all(|r| r.method != "PUT" && r.method != "PATCH"));
}

#[tokio::test]
async fn expiring_operation_is_refreshed_from_reservation() {
    // Part 1 expires 30 s after NOW (< 60 s margin): the client must GET the file and use the
    // refreshed URL for the same offset/length.
    let mock = start(|rec: &Rec, n, base: &str| match rec.key().as_str() {
        "POST /v1/buildUploadFiles" => created(upload_file_doc(
            base,
            "AWAITING_UPLOAD",
            vec![
                op(base, 1, 0, 20, "2026-12-10T12:00:30Z", "old"),
                op(base, 2, 20, 5, FAR, ""),
            ],
        )),
        "GET /v1/buildUploadFiles/FILE1" => ok(upload_file_doc(
            base,
            "AWAITING_UPLOAD",
            vec![op(base, 1, 0, 20, FAR, "new"), op(base, 2, 20, 5, FAR, "")],
        )),
        "PUT /upload/part1old" => status(500),
        _ => happy_upload_handler(rec, n, base),
    })
    .await;
    let (c, vk) = client(&mock);
    let dir = write_ipa(IPA);
    c.upload_build(&spec(&dir)).await.unwrap();
    assert_eq!(mock.count("PUT /upload/part1old"), 0);
    assert_eq!(mock.count("PUT /upload/part1new"), 1);
    let refresh = mock
        .requests()
        .into_iter()
        .find(|r| r.key() == "GET /v1/buildUploadFiles/FILE1")
        .unwrap();
    assert_api_auth(&refresh, &vk);
}

#[tokio::test]
async fn forbidden_part_refreshes_once_then_succeeds() {
    let mock = start(|rec: &Rec, n, base: &str| match rec.key().as_str() {
        "POST /v1/buildUploadFiles" => created(upload_file_doc(
            base,
            "AWAITING_UPLOAD",
            vec![op(base, 1, 0, 25, FAR, "old")],
        )),
        "GET /v1/buildUploadFiles/FILE1" => ok(upload_file_doc(
            base,
            "AWAITING_UPLOAD",
            vec![op(base, 1, 0, 25, FAR, "new")],
        )),
        "PUT /upload/part1old" => status(403),
        _ => happy_upload_handler(rec, n, base),
    })
    .await;
    let (c, _) = client(&mock);
    let dir = write_ipa(IPA);
    c.upload_build(&spec(&dir)).await.unwrap();
    assert_eq!(mock.count("PUT /upload/part1old"), 1);
    assert_eq!(mock.count("PUT /upload/part1new"), 1);
}

#[tokio::test]
async fn commit_after_ambiguous_failure_checks_state_instead_of_repatching() {
    let mock = start(|rec: &Rec, n, base: &str| match rec.key().as_str() {
        "PATCH /v1/buildUploadFiles/FILE1" => status(502),
        "GET /v1/buildUploadFiles/FILE1" => ok(upload_file_doc(base, "UPLOAD_COMPLETE", vec![])),
        _ => happy_upload_handler(rec, n, base),
    })
    .await;
    let (c, _) = client(&mock);
    let dir = write_ipa(IPA);
    c.upload_build(&spec(&dir)).await.unwrap();
    assert_eq!(mock.count("PATCH /v1/buildUploadFiles/FILE1"), 1);
    assert_eq!(mock.count("GET /v1/buildUploadFiles/FILE1"), 1);
}

#[tokio::test]
async fn commit_reports_failed_delivery_state() {
    let mock = start(|rec: &Rec, n, base: &str| match rec.key().as_str() {
        "PATCH /v1/buildUploadFiles/FILE1" => ok(json!({"data": {"type": "buildUploadFiles", "id": "FILE1", "attributes": {
            "assetDeliveryState": {"state": "FAILED", "errors": [{"code": "SIZE_MISMATCH", "description": "Received 20 of 25 bytes"}]}}}})),
        _ => happy_upload_handler(rec, n, base),
    })
    .await;
    let (c, _) = client(&mock);
    let dir = write_ipa(IPA);
    let err = c.upload_build(&spec(&dir)).await.unwrap_err();
    assert!(
        err.to_string()
            .contains("SIZE_MISMATCH: Received 20 of 25 bytes"),
        "{err}"
    );
    assert!(err.has_code("SIZE_MISMATCH"));
}

#[tokio::test]
async fn apple_error_json_is_mapped_and_post_is_not_retried_on_5xx() {
    let mock = start(|rec: &Rec, n, base: &str| match rec.key().as_str() {
        "POST /v1/buildUploads" if n == 0 => apple_error(
            500,
            "UNEXPECTED_ERROR",
            "An unexpected error occurred.",
            "boom",
        ),
        _ => happy_upload_handler(rec, n, base),
    })
    .await;
    let (c, _) = client(&mock);
    let dir = write_ipa(IPA);
    let err = c.upload_build(&spec(&dir)).await.unwrap_err();
    assert_eq!(
        mock.count("POST /v1/buildUploads"),
        1,
        "POST create must not be retried after a 5xx"
    );
    assert_eq!(err.status(), Some(500));
    assert!(err.has_code("UNEXPECTED_ERROR"));

    let mock = start(|rec: &Rec, n, base: &str| match rec.key().as_str() {
        "POST /v1/buildUploads" => apple_error(
            409,
            "ENTITY_ERROR.ATTRIBUTE.INVALID.DUPLICATE",
            "The provided entity includes an attribute with a value that has already been used",
            "The bundle version must be higher than the previously uploaded version: '42'.",
        ),
        _ => happy_upload_handler(rec, n, base),
    })
    .await;
    let (c, _) = client(&mock);
    let err = c.upload_build(&spec(&dir)).await.unwrap_err();
    match &err {
        AscError::Api {
            method,
            path,
            status,
            errors,
        } => {
            assert_eq!(
                (method.as_str(), path.as_str(), *status),
                ("POST", "/v1/buildUploads", 409)
            );
            assert_eq!(errors[0].code, "ENTITY_ERROR.ATTRIBUTE.INVALID.DUPLICATE");
            assert_eq!(errors[0].status, "409");
        }
        other => panic!("expected Api error, got {other:?}"),
    }
    let msg = err.to_string();
    assert!(
        msg.contains("HTTP 409") && msg.contains("must be higher"),
        "{msg}"
    );
    let core: macbox_core::Error = err.into();
    assert!(
        matches!(&core, macbox_core::Error::Protocol(m) if m.contains("ENTITY_ERROR.ATTRIBUTE.INVALID.DUPLICATE"))
    );
}

#[tokio::test]
async fn rate_limit_429_is_retried_and_header_parsed() {
    let mock = start(|rec: &Rec, n, _base: &str| match rec.key().as_str() {
        "GET /v1/builds/B1" if n == 0 => Reply {
            status: 429,
            body: Some(json!({"errors": [{"status": "429", "code": "RATE_LIMIT_EXCEEDED", "title": "t", "detail": "d"}]})),
            headers: vec![("retry-after", "0".into()), ("x-rate-limit", "user-hour-lim:3500;user-hour-rem:0;".into())],
        },
        "GET /v1/builds/B1" => Reply {
            status: 200,
            body: Some(json!({"data": {"type": "builds", "id": "B1", "attributes": {"processingState": "VALID", "version": "42"}}})),
            headers: vec![("x-rate-limit", "user-hour-lim:3500;user-hour-rem:3499;".into())],
        },
        _ => status(404),
    })
    .await;
    let (c, _) = client(&mock);
    let b = c.get_build("B1").await.unwrap();
    assert_eq!(b.processing_state.as_deref(), Some("VALID"));
    assert_eq!(mock.count("GET /v1/builds/B1"), 2);
    assert_eq!(
        c.last_rate_limit(),
        Some(RateLimit {
            hour_limit: Some(3500),
            hour_remaining: Some(3499)
        })
    );
}

#[tokio::test]
async fn unauthorized_remints_token_and_retries() {
    let mock = start(|rec: &Rec, n, _base: &str| match rec.key().as_str() {
        "GET /v1/builds/B1" if n == 0 => apple_error(401, "NOT_AUTHORIZED", "Authentication credentials are missing or invalid.", "x"),
        "GET /v1/builds/B1" => ok(json!({"data": {"type": "builds", "id": "B1", "attributes": {"processingState": "PROCESSING"}}})),
        _ => status(404),
    })
    .await;
    let (c, vk) = client(&mock);
    c.get_build("B1").await.unwrap();
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 2);
    for r in &reqs {
        assert_api_auth(r, &vk);
    }

    // Persistent 401 gives up after the configured budget with a clear error.
    let mock = start(|_: &Rec, _n, _base: &str| {
        apple_error(
            401,
            "NOT_AUTHORIZED",
            "Authentication credentials are missing or invalid.",
            "x",
        )
    })
    .await;
    let (c, _) = client(&mock);
    let err = c.get_build("B1").await.unwrap_err();
    assert_eq!(err.status(), Some(401));
    assert_eq!(mock.requests().len(), 3);
}

#[tokio::test]
async fn transport_errors_do_not_leak_presigned_signature() {
    // Reservation points at a closed port; the error must not contain the signature query.
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let mock = start(move |rec: &Rec, n, base: &str| match rec.key().as_str() {
        "POST /v1/buildUploadFiles" => created(upload_file_doc(
            base,
            "AWAITING_UPLOAD",
            vec![op(&format!("http://{closed}"), 1, 0, 25, FAR, "")],
        )),
        _ => happy_upload_handler(rec, n, base),
    })
    .await;
    let (c, _) = client(&mock);
    let dir = write_ipa(IPA);
    let err = c.upload_build(&spec(&dir)).await.unwrap_err();
    let msg = format!("{err} {err:?}");
    assert!(matches!(err, AscError::Transport { .. }), "{msg}");
    assert!(!msg.contains("supersecret"), "signature leaked: {msg}");
    assert!(msg.contains("<redacted>"), "{msg}");
    assert_eq!(mock.count("PATCH /v1/buildUploadFiles/FILE1"), 0);
}

// ------------------------------------------------------------------------------------------
// Processing
// ------------------------------------------------------------------------------------------

fn bu_doc(state: &str, build: Option<&str>, errors: Value) -> Value {
    let mut d = json!({"data": {"type": "buildUploads", "id": "BU1", "attributes": {
        "cfBundleShortVersionString": "1.2.0", "cfBundleVersion": "42", "platform": "IOS",
        "state": {"state": state, "errors": errors, "warnings": [{"code": "W1", "description": "a warning"}], "infos": []}}}});
    if let Some(b) = build {
        d["data"]["relationships"] = json!({"build": {"data": {"type": "builds", "id": b}}});
    }
    d
}

fn build_doc(state: &str) -> Value {
    json!({"data": {"type": "builds", "id": "B1", "attributes": {"version": "42", "processingState": state}}})
}

fn build_ref() -> BuildRef {
    BuildRef {
        app_id: "123".into(),
        build_upload_id: "BU1".into(),
        build_upload_file_id: "FILE1".into(),
    }
}

#[tokio::test]
async fn wait_for_processing_reaches_valid() {
    let mock = start(|rec: &Rec, n, _base: &str| match (rec.key().as_str(), n) {
        ("GET /v1/buildUploads/BU1", 0) => ok(bu_doc("PROCESSING", None, json!([]))),
        ("GET /v1/buildUploads/BU1", 1) => ok(bu_doc("PROCESSING", Some("B1"), json!([]))),
        ("GET /v1/buildUploads/BU1", _) => ok(bu_doc("COMPLETE", Some("B1"), json!([]))),
        ("GET /v1/builds/B1", 0 | 1) => ok(build_doc("PROCESSING")),
        ("GET /v1/builds/B1", _) => ok(build_doc("VALID")),
        _ => status(404),
    })
    .await;
    let (c, vk) = client(&mock);
    let out = c.wait_for_processing(&build_ref()).await.unwrap();
    assert_eq!(out.build_id, "B1");
    assert_eq!(out.processing_state, "VALID");
    assert_eq!(out.upload_warnings[0].code.as_deref(), Some("W1"));
    let targets: Vec<String> = mock.requests().iter().map(Rec::target).collect();
    assert_eq!(
        targets,
        vec![
            "GET /v1/buildUploads/BU1?include=build",
            "GET /v1/buildUploads/BU1?include=build",
            "GET /v1/builds/B1",
            "GET /v1/buildUploads/BU1?include=build",
            "GET /v1/builds/B1",
            // upload COMPLETE with build id: stop polling it, only the build now
            "GET /v1/builds/B1",
        ]
    );
    for r in &mock.requests() {
        assert_api_auth(r, &vk);
    }
}

#[tokio::test]
async fn wait_for_processing_upload_failed_lists_every_error() {
    let mock = start(|rec: &Rec, n, _base: &str| match (rec.key().as_str(), n) {
        ("GET /v1/buildUploads/BU1", 0) => ok(bu_doc("PROCESSING", None, json!([]))),
        ("GET /v1/buildUploads/BU1", _) => ok(bu_doc(
            "FAILED",
            None,
            json!([{"code": "90034", "description": "Missing or invalid signature."},
                   {"code": "90713", "description": "Missing Info.plist value CFBundleIconName."}]),
        )),
        _ => status(404),
    })
    .await;
    let (c, _) = client(&mock);
    let err = c.wait_for_processing(&build_ref()).await.unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("90034: Missing or invalid signature.")
            && msg.contains("90713: Missing Info.plist value CFBundleIconName."),
        "{msg}"
    );
    assert!(err.has_code("90713"));
}

#[tokio::test]
async fn wait_for_processing_invalid_build() {
    let mock = start(|rec: &Rec, n, _base: &str| match (rec.key().as_str(), n) {
        ("GET /v1/buildUploads/BU1", 0) => ok(bu_doc("COMPLETE", Some("B1"), json!([]))),
        ("GET /v1/buildUploads/BU1", _) => ok(bu_doc(
            "COMPLETE",
            Some("B1"),
            json!([{"code": "90725", "description": "SDK version issue."}]),
        )),
        ("GET /v1/builds/B1", 0) => ok(build_doc("PROCESSING")),
        ("GET /v1/builds/B1", _) => ok(build_doc("INVALID")),
        _ => status(404),
    })
    .await;
    let (c, _) = client(&mock);
    let err = c.wait_for_processing(&build_ref()).await.unwrap_err();
    assert!(
        matches!(&err, AscError::BuildNotValid { state, .. } if state == "INVALID"),
        "{err}"
    );
    assert!(
        err.to_string().contains("90725: SDK version issue."),
        "{err}"
    );
}

#[tokio::test]
async fn wait_for_processing_times_out_with_backoff() {
    let mock = start(|rec: &Rec, _n, _base: &str| match rec.key().as_str() {
        "GET /v1/buildUploads/BU1" => ok(bu_doc("PROCESSING", None, json!([]))),
        _ => status(404),
    })
    .await;
    let mut cfg = test_config();
    cfg.poll = PollPolicy {
        initial_interval: Duration::from_millis(10),
        factor: 2.0,
        max_interval: Duration::from_millis(40),
        timeout: Duration::from_millis(200),
    };
    let (c, _) = client_with(&mock, cfg);
    let started = std::time::Instant::now();
    let err = c.wait_for_processing(&build_ref()).await.unwrap_err();
    assert!(matches!(err, AscError::Timeout { .. }), "{err}");
    let polls = mock.count("GET /v1/buildUploads/BU1");
    // 10+20+40+40+40+40 ms schedule: far fewer polls than a fixed 10 ms interval would make.
    assert!((4..=9).contains(&polls), "polls={polls}");
    assert!(started.elapsed() < Duration::from_secs(2));
    let core: macbox_core::Error = err.into();
    assert!(matches!(core, macbox_core::Error::Timeout(..)));
}

// ------------------------------------------------------------------------------------------
// Export compliance, TestFlight, App Review
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn export_compliance_and_testflight_requests() {
    let mock = start(|rec: &Rec, _n, _base: &str| match rec.key().as_str() {
        "PATCH /v1/builds/B1" => ok(json!({"data": {"type": "builds", "id": "B1", "attributes": {"usesNonExemptEncryption": false, "processingState": "VALID"}}})),
        "GET /v1/betaGroups" => ok(json!({"data": [
            {"type": "betaGroups", "id": "G0", "attributes": {"name": "QA Team Extra", "isInternalGroup": false}},
            {"type": "betaGroups", "id": "G1", "attributes": {"name": "QA Team", "isInternalGroup": false, "hasAccessToAllBuilds": false}}
        ]})),
        "POST /v1/builds/B1/relationships/betaGroups" => no_content(),
        "GET /v1/betaBuildLocalizations" => ok(json!({"data": []})),
        "POST /v1/betaBuildLocalizations" => created(json!({"data": {"type": "betaBuildLocalizations", "id": "L1"}})),
        "POST /v1/betaAppReviewSubmissions" => created(json!({"data": {"type": "betaAppReviewSubmissions", "id": "S1", "attributes": {"betaReviewState": "WAITING_FOR_REVIEW"}}})),
        _ => status(404),
    })
    .await;
    let (c, vk) = client(&mock);
    let b = c.set_export_compliance("B1", false).await.unwrap();
    assert_eq!(b.uses_non_exempt_encryption, Some(false));
    let g = c.find_beta_group("123", "QA Team").await.unwrap().unwrap();
    assert_eq!(g.id, "G1");
    c.add_to_testflight_groups("B1", &["G1", "G2"])
        .await
        .unwrap();
    assert_eq!(
        c.set_what_to_test("B1", "en-US", "Try the new tab")
            .await
            .unwrap(),
        "L1"
    );
    let (sid, st) = c.submit_for_beta_review("B1").await.unwrap();
    assert_eq!(
        (sid.as_str(), st.as_deref()),
        ("S1", Some("WAITING_FOR_REVIEW"))
    );

    let reqs = mock.requests();
    for r in &reqs {
        assert_api_auth(r, &vk);
    }
    let targets: Vec<String> = reqs.iter().map(Rec::target).collect();
    assert_eq!(
        targets,
        vec![
            "PATCH /v1/builds/B1",
            "GET /v1/betaGroups?filter[app]=123&filter[name]=QA%20Team",
            "POST /v1/builds/B1/relationships/betaGroups",
            "GET /v1/betaBuildLocalizations?filter[build]=B1&filter[locale]=en-US",
            "POST /v1/betaBuildLocalizations",
            "POST /v1/betaAppReviewSubmissions",
        ]
    );
    assert_eq!(
        reqs[0].json(),
        json!({"data": {"type": "builds", "id": "B1", "attributes": {"usesNonExemptEncryption": false}}})
    );
    assert_eq!(
        reqs[2].json(),
        json!({"data": [{"type": "betaGroups", "id": "G1"}, {"type": "betaGroups", "id": "G2"}]})
    );
    assert_eq!(
        reqs[4].json(),
        json!({"data": {"type": "betaBuildLocalizations", "attributes": {"locale": "en-US", "whatsNew": "Try the new tab"},
            "relationships": {"build": {"data": {"type": "builds", "id": "B1"}}}}})
    );
    assert_eq!(
        reqs[5].json(),
        json!({"data": {"type": "betaAppReviewSubmissions", "relationships": {"build": {"data": {"type": "builds", "id": "B1"}}}}})
    );
}

#[tokio::test]
async fn submit_for_review_creates_version_and_submission() {
    let mock = start(|rec: &Rec, _n, _base: &str| match rec.key().as_str() {
        "GET /v1/apps/123/appStoreVersions" => ok(json!({"data": []})),
        "POST /v1/appStoreVersions" => created(json!({"data": {"type": "appStoreVersions", "id": "V1"}})),
        "PATCH /v1/appStoreVersions/V1/relationships/build" => no_content(),
        "GET /v1/reviewSubmissions" => ok(json!({"data": []})),
        "POST /v1/reviewSubmissions" => created(json!({"data": {"type": "reviewSubmissions", "id": "R1", "attributes": {"state": "READY_FOR_REVIEW"}}})),
        "POST /v1/reviewSubmissionItems" => created(json!({"data": {"type": "reviewSubmissionItems", "id": "I1"}})),
        "PATCH /v1/reviewSubmissions/R1" => ok(json!({"data": {"type": "reviewSubmissions", "id": "R1", "attributes": {"state": "WAITING_FOR_REVIEW"}}})),
        _ => status(404),
    })
    .await;
    let (c, vk) = client(&mock);
    let out = c
        .submit_for_review(&ReviewRequest {
            app_id: "123".into(),
            build_id: "B1".into(),
            version_string: "1.2.0".into(),
            platform: Platform::Ios,
            release_type: Some(ReleaseType::AfterApproval),
            include_other_items: false,
        })
        .await
        .unwrap();
    assert_eq!(
        out,
        ReviewSubmissionRef {
            review_submission_id: "R1".into(),
            app_store_version_id: "V1".into(),
            review_submission_item_id: "I1".into(),
            state: Some("WAITING_FOR_REVIEW".into()),
            created_version: true,
        }
    );
    let reqs = mock.requests();
    for r in &reqs {
        assert_api_auth(r, &vk);
    }
    let targets: Vec<String> = reqs.iter().map(Rec::target).collect();
    assert_eq!(
        targets,
        vec![
            "GET /v1/apps/123/appStoreVersions?filter[versionString]=1.2.0&filter[platform]=IOS",
            "POST /v1/appStoreVersions",
            "PATCH /v1/appStoreVersions/V1/relationships/build",
            "GET /v1/reviewSubmissions?filter[app]=123&filter[state]=READY_FOR_REVIEW&filter[platform]=IOS",
            "POST /v1/reviewSubmissions",
            "POST /v1/reviewSubmissionItems",
            "PATCH /v1/reviewSubmissions/R1",
        ]
    );
    assert_eq!(
        reqs[1].json(),
        json!({"data": {"type": "appStoreVersions", "attributes": {"platform": "IOS", "versionString": "1.2.0", "releaseType": "AFTER_APPROVAL"},
            "relationships": {"app": {"data": {"type": "apps", "id": "123"}}}}})
    );
    assert_eq!(
        reqs[2].json(),
        json!({"data": {"type": "builds", "id": "B1"}})
    );
    assert_eq!(
        reqs[4].json(),
        json!({"data": {"type": "reviewSubmissions", "attributes": {"platform": "IOS"},
            "relationships": {"app": {"data": {"type": "apps", "id": "123"}}}}})
    );
    assert_eq!(
        reqs[5].json(),
        json!({"data": {"type": "reviewSubmissionItems", "relationships": {
            "reviewSubmission": {"data": {"type": "reviewSubmissions", "id": "R1"}},
            "appStoreVersion": {"data": {"type": "appStoreVersions", "id": "V1"}}}}})
    );
    assert_eq!(
        reqs[6].json(),
        json!({"data": {"type": "reviewSubmissions", "id": "R1", "attributes": {"submitted": true}}})
    );
}

#[tokio::test]
async fn submit_for_review_reuses_version_and_open_submission_and_surfaces_missing_metadata() {
    let mock = start(|rec: &Rec, _n, _base: &str| match rec.key().as_str() {
        "GET /v1/apps/123/appStoreVersions" => ok(json!({"data": [{"type": "appStoreVersions", "id": "V9", "attributes": {"versionString": "1.2.0"}}]})),
        "PATCH /v1/appStoreVersions/V9/relationships/build" => no_content(),
        "GET /v1/reviewSubmissions" => ok(json!({"data": [{"type": "reviewSubmissions", "id": "R9", "attributes": {"state": "READY_FOR_REVIEW"}}]})),
        "GET /v1/reviewSubmissions/R9/items" => ok(json!({"data": []})),
        "POST /v1/reviewSubmissionItems" => created(json!({"data": {"type": "reviewSubmissionItems", "id": "I9"}})),
        "PATCH /v1/reviewSubmissions/R9" => apple_error(
            409,
            "STATE_ERROR.ENTITY_STATE_INVALID",
            "appStoreVersions with id 'V9' is not in valid state.",
            "You must provide a screenshot for iPhone 6.9\" display.",
        ),
        _ => status(404),
    })
    .await;
    let (c, _) = client(&mock);
    let err = c
        .submit_for_review(&ReviewRequest {
            app_id: "123".into(),
            build_id: "B1".into(),
            version_string: "1.2.0".into(),
            platform: Platform::Ios,
            release_type: None,
            include_other_items: false,
        })
        .await
        .unwrap_err();
    assert_eq!(mock.count("POST /v1/appStoreVersions"), 0);
    assert_eq!(mock.count("POST /v1/reviewSubmissions"), 0);
    assert!(err.has_code("STATE_ERROR.ENTITY_STATE_INVALID"));
    assert!(err.to_string().contains("screenshot"), "{err}");
    assert_eq!(mock.count("POST /v1/reviewSubmissionItems"), 1);
    // A 409 is a definite answer: not re-sent, no state read.
    assert_eq!(mock.count("PATCH /v1/reviewSubmissions/R9"), 1);
    assert_eq!(mock.count("GET /v1/reviewSubmissions/R9"), 0);
}

fn review_req() -> ReviewRequest {
    ReviewRequest {
        app_id: "123".into(),
        build_id: "B1".into(),
        version_string: "1.2.0".into(),
        platform: Platform::Ios,
        release_type: None,
        include_other_items: false,
    }
}

fn reuse_routes(rec: &Rec, items: &Value) -> Option<Reply> {
    Some(match rec.key().as_str() {
        "GET /v1/apps/123/appStoreVersions" => ok(
            json!({"data": [{"type": "appStoreVersions", "id": "V9", "attributes": {"versionString": "1.2.0"}}]}),
        ),
        "PATCH /v1/appStoreVersions/V9/relationships/build" => no_content(),
        "GET /v1/reviewSubmissions" => ok(
            json!({"data": [{"type": "reviewSubmissions", "id": "R9", "attributes": {"state": "READY_FOR_REVIEW"}}]}),
        ),
        "GET /v1/reviewSubmissions/R9/items" => ok(items.clone()),
        "POST /v1/reviewSubmissionItems" => {
            created(json!({"data": {"type": "reviewSubmissionItems", "id": "I-new"}}))
        }
        _ => return None,
    })
}

#[tokio::test]
async fn submit_for_review_rerun_reuses_existing_item_instead_of_reposting() {
    // A previous run added V9 to R9 and then failed at `submitted: true`.
    let items = json!({"data": [{"type": "reviewSubmissionItems", "id": "I9", "attributes": {"state": "READY_FOR_REVIEW"},
        "relationships": {"appStoreVersion": {"data": {"type": "appStoreVersions", "id": "V9"}}}}]});
    let mock = start(move |rec: &Rec, _n, _base: &str| {
        reuse_routes(rec, &items).unwrap_or_else(|| match rec.key().as_str() {
            "PATCH /v1/reviewSubmissions/R9" => ok(json!({"data": {"type": "reviewSubmissions", "id": "R9", "attributes": {"state": "WAITING_FOR_REVIEW"}}})),
            _ => status(404),
        })
    })
    .await;
    let (c, _) = client(&mock);
    let out = c.submit_for_review(&review_req()).await.unwrap();
    assert_eq!(out.review_submission_item_id, "I9");
    assert_eq!(out.state.as_deref(), Some("WAITING_FOR_REVIEW"));
    assert_eq!(mock.count("POST /v1/reviewSubmissionItems"), 0);
    let targets: Vec<String> = mock.requests().iter().map(Rec::target).collect();
    assert!(
        targets.contains(&"GET /v1/reviewSubmissions/R9/items?include=appStoreVersion".to_string()),
        "{targets:?}"
    );
}

#[tokio::test]
async fn submit_for_review_refuses_foreign_items_unless_opted_in() {
    let items = json!({"data": [{"type": "reviewSubmissionItems", "id": "I7",
        "relationships": {"inAppPurchaseVersion": {"data": {"type": "inAppPurchaseVersions", "id": "IAP1"}}}}]});
    let mock = start(move |rec: &Rec, _n, _base: &str| {
        reuse_routes(rec, &items).unwrap_or_else(|| match rec.key().as_str() {
            "PATCH /v1/reviewSubmissions/R9" => ok(json!({"data": {"type": "reviewSubmissions", "id": "R9", "attributes": {"state": "WAITING_FOR_REVIEW"}}})),
            _ => status(404),
        })
    })
    .await;
    let (c, _) = client(&mock);
    let err = c
        .submit_for_review(&review_req())
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("R9") && err.contains("IAP1") && err.contains("include_other_items"),
        "{err}"
    );
    assert_eq!(mock.count("POST /v1/reviewSubmissionItems"), 0);
    assert_eq!(mock.count("PATCH /v1/reviewSubmissions/R9"), 0);

    let mut req = review_req();
    req.include_other_items = true;
    let out = c.submit_for_review(&req).await.unwrap();
    assert_eq!(out.review_submission_item_id, "I-new");
    assert_eq!(mock.count("POST /v1/reviewSubmissionItems"), 1);
}

#[tokio::test]
async fn submit_patch_lost_response_reads_state_instead_of_resending() {
    let mock = start(|rec: &Rec, _n, _base: &str| {
        reuse_routes(rec, &json!({"data": []})).unwrap_or_else(|| match rec.key().as_str() {
            // Apple applied it, but the response was a 502.
            "PATCH /v1/reviewSubmissions/R9" => status(502),
            "GET /v1/reviewSubmissions/R9" => ok(json!({"data": {"type": "reviewSubmissions", "id": "R9", "attributes": {"state": "WAITING_FOR_REVIEW"}}})),
            _ => status(404),
        })
    })
    .await;
    let (c, _) = client(&mock);
    let out = c.submit_for_review(&review_req()).await.unwrap();
    assert_eq!(out.state.as_deref(), Some("WAITING_FOR_REVIEW"));
    assert_eq!(mock.count("PATCH /v1/reviewSubmissions/R9"), 1);
    assert_eq!(mock.count("GET /v1/reviewSubmissions/R9"), 1);
}

#[tokio::test]
async fn submit_patch_failed_before_apple_is_resent_after_state_check() {
    let mock = start(|rec: &Rec, n, _base: &str| {
        reuse_routes(rec, &json!({"data": []})).unwrap_or_else(|| match rec.key().as_str() {
            "PATCH /v1/reviewSubmissions/R9" if n == 0 => status(503),
            "PATCH /v1/reviewSubmissions/R9" => ok(json!({"data": {"type": "reviewSubmissions", "id": "R9", "attributes": {"state": "WAITING_FOR_REVIEW"}}})),
            "GET /v1/reviewSubmissions/R9" => ok(json!({"data": {"type": "reviewSubmissions", "id": "R9", "attributes": {"state": "READY_FOR_REVIEW"}}})),
            _ => status(404),
        })
    })
    .await;
    let (c, _) = client(&mock);
    let out = c.submit_for_review(&review_req()).await.unwrap();
    assert_eq!(out.state.as_deref(), Some("WAITING_FOR_REVIEW"));
    assert_eq!(mock.count("PATCH /v1/reviewSubmissions/R9"), 2);
    assert_eq!(mock.count("GET /v1/reviewSubmissions/R9"), 1);
}

#[tokio::test]
async fn cancel_after_ambiguous_failure_reads_state() {
    let mock = start(|rec: &Rec, _n, _base: &str| match rec.key().as_str() {
        "PATCH /v1/reviewSubmissions/R9" => status(500),
        "GET /v1/reviewSubmissions/R9" => ok(json!({"data": {"type": "reviewSubmissions", "id": "R9", "attributes": {"state": "CANCELING"}}})),
        _ => status(404),
    })
    .await;
    let (c, _) = client(&mock);
    assert_eq!(
        c.cancel_review_submission("R9").await.unwrap().as_deref(),
        Some("CANCELING")
    );
    assert_eq!(mock.count("PATCH /v1/reviewSubmissions/R9"), 1);
    let sent = mock
        .requests()
        .into_iter()
        .find(|r| r.method == "PATCH")
        .unwrap()
        .json();
    assert_eq!(
        sent,
        json!({"data": {"type": "reviewSubmissions", "id": "R9", "attributes": {"canceled": true}}})
    );
}

#[tokio::test]
async fn what_to_test_patches_existing_localization() {
    let mock = start(|rec: &Rec, _n, _base: &str| match rec.key().as_str() {
        "GET /v1/betaBuildLocalizations" => ok(json!({"data": [
            {"type": "betaBuildLocalizations", "id": "L7", "attributes": {"locale": "en-US", "whatsNew": null}}
        ]})),
        "PATCH /v1/betaBuildLocalizations/L7" => ok(json!({"data": {"type": "betaBuildLocalizations", "id": "L7"}})),
        _ => status(404),
    })
    .await;
    let (c, vk) = client(&mock);
    assert_eq!(
        c.set_what_to_test("B1", "en-US", "New tab").await.unwrap(),
        "L7"
    );
    let reqs = mock.requests();
    for r in &reqs {
        assert_api_auth(r, &vk);
    }
    let targets: Vec<String> = reqs.iter().map(Rec::target).collect();
    assert_eq!(
        targets,
        vec![
            "GET /v1/betaBuildLocalizations?filter[build]=B1&filter[locale]=en-US",
            "PATCH /v1/betaBuildLocalizations/L7",
        ]
    );
    assert_eq!(
        reqs[1].json(),
        json!({"data": {"type": "betaBuildLocalizations", "id": "L7", "attributes": {"whatsNew": "New tab"}}})
    );
    assert_eq!(mock.count("POST /v1/betaBuildLocalizations"), 0);
}
