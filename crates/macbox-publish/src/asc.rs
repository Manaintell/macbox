//! App Store Connect (ASC) API client: build upload, processing, TestFlight and App Review.
//!
//! Everything here follows Apple's App Store Connect API as described in
//! `docs/research/publish-asc-upload.md` (which cites Apple's OpenAPI spec 4.6.1,
//! `https://developer.apple.com/sample-code/app-store-connect/app-store-connect-openapi-specification.zip`,
//! as `spec#/...`). Nothing in this module has been run against Apple's servers; it is
//! verified against a local mock that asserts the exact requests described by the spec.
//!
//! # Flow
//!
//! 1. [`AscAuth`] mints ES256 JWTs (`generating-tokens-for-api-requests`): header
//!    `{alg:"ES256",kid,typ:"JWT"}`, payload `{iss,iat,exp,aud:"appstoreconnect-v1"}` for team
//!    keys or `{sub:"user",iat,exp,aud}` for individual keys, lifetime at most 20 minutes.
//!    No `scope` is ever sent (scoped tokens are GET-only, research §1).
//! 2. [`AscClient::upload_build`]: `POST /v1/buildUploads` → `POST /v1/buildUploadFiles`
//!    (reservation, one `ASSET` file) → send every returned `uploadOperations[]` part to its
//!    presigned URL (no JWT, exactly the given `requestHeaders`) → `PATCH
//!    /v1/buildUploadFiles/{id}` with `uploaded: true` (spec `BuildUploadFileUpdateRequest`).
//! 3. [`AscClient::wait_for_processing`]: poll `GET /v1/buildUploads/{id}?include=build`
//!    (`BuildUploadState`) and then `GET /v1/builds/{id}` (`processingState` must be `VALID`).
//! 4. [`AscClient::set_export_compliance`], [`AscClient::add_to_testflight_groups`],
//!    [`AscClient::set_what_to_test`], [`AscClient::submit_for_beta_review`],
//!    [`AscClient::submit_for_review`].
//!
//! # Retry rules
//!
//! * GET, PATCH and DELETE are retried on network errors, 5xx and 429 (with backoff,
//!   honouring `Retry-After`).
//! * POST (record creation) is retried **only** on 429 and 401: after a 5xx or a dropped
//!   connection the record may already exist, so a blind retry could create a duplicate
//!   build upload. The error is surfaced instead.
//! * 401 re-mints the token and retries a few times (a freshly created key can briefly
//!   return 401, research §7).
//! * Presigned part uploads are retried on network errors and 5xx; a 403 (typically an
//!   expired signature) refreshes the operation from `GET /v1/buildUploadFiles/{id}`.
//! * The commit PATCH is not blindly repeated: after an ambiguous failure the file's
//!   `assetDeliveryState` is read first (research §2.4).
//! * The same holds for the review-submission PATCHes (`submitted: true`, `canceled: true`):
//!   they change state, so they are sent without 5xx/network retries, and after an ambiguous
//!   failure `GET /v1/reviewSubmissions/{id}` decides whether the change already happened.
//!
//! # Secrets
//!
//! The `.p8` key never appears in `Debug`/`Display` output, the JWT is never logged, and
//! presigned URLs are reported without their query string (which carries the signature).

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Digest as _;
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};

/// Production base URL (spec `#/servers/0/url`).
pub const DEFAULT_BASE_URL: &str = "https://api.appstoreconnect.apple.com";
/// JWT `aud` claim required by Apple.
pub const JWT_AUDIENCE: &str = "appstoreconnect-v1";
/// Apple rejects tokens whose `exp - iat` exceeds 20 minutes (except GET-only scoped tokens).
pub const MAX_TOKEN_LIFETIME: Duration = Duration::from_secs(20 * 60);
/// Lifetime used by [`AscClient`]: 19 minutes, leaving margin for clock skew.
pub const DEFAULT_TOKEN_LIFETIME: Duration = Duration::from_secs(19 * 60);

/// Env var holding the API key ID (the `kid`). Names are a macbox convention.
pub const ENV_KEY_ID: &str = "MACBOX_ASC_KEY_ID";
/// Env var holding the issuer ID (team keys). Unset means an individual key (`sub: "user"`).
pub const ENV_ISSUER_ID: &str = "MACBOX_ASC_ISSUER_ID";
/// Env var holding a path to the `AuthKey_<KEYID>.p8` file.
pub const ENV_KEY_PATH: &str = "MACBOX_ASC_KEY_PATH";
/// Env var holding the `.p8` PEM contents directly (alternative to [`ENV_KEY_PATH`]).
pub const ENV_KEY_P8: &str = "MACBOX_ASC_KEY_P8";

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// One entry of Apple's `ErrorResponse.errors[]` (spec `#/components/schemas/ErrorResponse`).
/// `status`, `code`, `title` and `detail` are required by the spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppleApiError {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub detail: String,
    /// `{pointer}` or `{parameter}`.
    #[serde(default)]
    pub source: Option<Value>,
}

/// `StateDetail` / `AppMediaStateError`: `{code, description}` (spec).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StateDetail {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

impl fmt::Display for StateDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.code, &self.description) {
            (Some(c), Some(d)) => write!(f, "{c}: {d}"),
            (Some(c), None) => write!(f, "{c}"),
            (None, Some(d)) => write!(f, "{d}"),
            (None, None) => write!(f, "(no detail)"),
        }
    }
}

fn join_details(details: &[StateDetail]) -> String {
    if details.is_empty() {
        return "no error details returned".into();
    }
    details
        .iter()
        .map(|d| d.to_string())
        .collect::<Vec<_>>()
        .join("; ")
}

fn join_api_errors(errors: &[AppleApiError]) -> String {
    if errors.is_empty() {
        return "no error body".into();
    }
    errors
        .iter()
        .map(|e| {
            let mut s = format!("[{}] {}: {} ({})", e.status, e.code, e.title, e.detail);
            if let Some(src) = &e.source {
                s.push_str(&format!(" source={src}"));
            }
            s
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Errors from the App Store Connect client. Converts into [`macbox_core::Error`].
#[derive(Debug, thiserror::Error)]
pub enum AscError {
    /// Apple answered with a non-success status; `errors` is the parsed `ErrorResponse`.
    #[error("App Store Connect {method} {path} returned HTTP {status}: {}", join_api_errors(.errors))]
    Api {
        method: String,
        path: String,
        status: u16,
        errors: Vec<AppleApiError>,
    },
    /// Network/TLS failure. URLs are stripped from the message.
    #[error("network error during {context}: {message}")]
    Transport { context: String, message: String },
    /// A presigned part upload was rejected. `url` has its query (signature) removed.
    #[error("upload of part {part} ({url}) failed with HTTP {status}")]
    PartRejected { part: u64, url: String, status: u16 },
    /// The build upload (`BuildUpload.state`) or file delivery reached FAILED.
    #[error("build upload {id} {stage} state {state}: {}", join_details(.errors))]
    UploadFailed {
        id: String,
        stage: &'static str,
        state: String,
        errors: Vec<StateDetail>,
    },
    /// The build finished processing as INVALID or FAILED (`Build.processingState`).
    #[error("build {build_id} processing ended as {state}; upload errors: {}", join_details(.errors))]
    BuildNotValid {
        build_id: String,
        state: String,
        errors: Vec<StateDetail>,
    },
    /// A build upload with the same version/build number already exists.
    #[error("a build upload for version {short_version} ({build_version}) already exists (buildUpload {existing_id}, state {state}); bump CFBundleVersion")]
    DuplicateBuild {
        short_version: String,
        build_version: String,
        existing_id: String,
        state: String,
    },
    #[error("timed out after {after:?} waiting for {what}")]
    Timeout { what: String, after: Duration },
    #[error("App Store Connect credentials: {0}")]
    Auth(String),
    #[error("unexpected App Store Connect response: {0}")]
    InvalidResponse(String),
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl AscError {
    /// HTTP status, when Apple answered.
    pub fn status(&self) -> Option<u16> {
        match self {
            AscError::Api { status, .. } | AscError::PartRejected { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// True if Apple reported this error `code` (API errors) or ITMS-style state code.
    pub fn has_code(&self, code: &str) -> bool {
        match self {
            AscError::Api { errors, .. } => errors.iter().any(|e| e.code == code),
            AscError::UploadFailed { errors, .. } | AscError::BuildNotValid { errors, .. } => {
                errors.iter().any(|e| e.code.as_deref() == Some(code))
            }
            _ => false,
        }
    }
}

impl From<AscError> for macbox_core::Error {
    fn from(e: AscError) -> Self {
        match e {
            AscError::Timeout { what, after } => macbox_core::Error::Timeout(after, what),
            AscError::Auth(m) => {
                macbox_core::Error::Config(format!("App Store Connect credentials: {m}"))
            }
            AscError::Invalid(m) => macbox_core::Error::Config(m),
            AscError::Io(e) => macbox_core::Error::Io(e),
            other => macbox_core::Error::Protocol(other.to_string()),
        }
    }
}

type AscResult<T> = std::result::Result<T, AscError>;

// ---------------------------------------------------------------------------------------------
// Auth / JWT
// ---------------------------------------------------------------------------------------------

/// App Store Connect API key. Construct from env/files at runtime; never hard-code keys.
#[derive(Clone)]
pub struct AscAuth {
    key_id: String,
    /// `None` for an individual key (payload uses `sub: "user"`).
    issuer_id: Option<String>,
    signing_key: SigningKey,
}

impl fmt::Debug for AscAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AscAuth")
            .field("key_id", &self.key_id)
            .field("issuer_id", &self.issuer_id)
            .field("p8", &"<redacted>")
            .finish()
    }
}

fn parse_p8(p8_pem: &str) -> AscResult<SigningKey> {
    use p256::pkcs8::DecodePrivateKey as _;
    let pem = p8_pem.trim();
    if let Ok(k) = SigningKey::from_pkcs8_pem(pem) {
        return Ok(k);
    }
    // Also accept SEC1 ("BEGIN EC PRIVATE KEY") in case the key was converted with openssl.
    if let Ok(sk) = p256::SecretKey::from_sec1_pem(pem) {
        return Ok(SigningKey::from(sk));
    }
    // Do not echo the input: it is secret material.
    Err(AscError::Auth(
        "could not parse the .p8 key: expected an ES256 (P-256) PKCS#8 PEM ('BEGIN PRIVATE KEY')"
            .into(),
    ))
}

impl AscAuth {
    /// Team key: payload carries `iss` = issuer ID.
    pub fn team_key(
        key_id: impl Into<String>,
        issuer_id: impl Into<String>,
        p8_pem: &str,
    ) -> AscResult<Self> {
        let key_id = key_id.into();
        let issuer_id = issuer_id.into();
        if key_id.trim().is_empty() || issuer_id.trim().is_empty() {
            return Err(AscError::Auth(
                "key ID and issuer ID must not be empty".into(),
            ));
        }
        Ok(Self {
            key_id,
            issuer_id: Some(issuer_id),
            signing_key: parse_p8(p8_pem)?,
        })
    }

    /// Individual key: payload carries `sub: "user"` and no `iss`.
    pub fn individual_key(key_id: impl Into<String>, p8_pem: &str) -> AscResult<Self> {
        let key_id = key_id.into();
        if key_id.trim().is_empty() {
            return Err(AscError::Auth("key ID must not be empty".into()));
        }
        Ok(Self {
            key_id,
            issuer_id: None,
            signing_key: parse_p8(p8_pem)?,
        })
    }

    /// Read [`ENV_KEY_ID`], optional [`ENV_ISSUER_ID`], and [`ENV_KEY_PATH`] or [`ENV_KEY_P8`].
    pub fn from_env() -> AscResult<Self> {
        Self::from_lookup(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
    }

    /// Same as [`AscAuth::from_env`] with an injectable variable lookup (for tests/config files).
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> AscResult<Self> {
        let key_id =
            lookup(ENV_KEY_ID).ok_or_else(|| AscError::Auth(format!("{ENV_KEY_ID} is not set")))?;
        let pem = match (lookup(ENV_KEY_P8), lookup(ENV_KEY_PATH)) {
            (Some(pem), _) => pem,
            (None, Some(path)) => std::fs::read_to_string(&path).map_err(|e| {
                AscError::Auth(format!("cannot read {ENV_KEY_PATH} file {path}: {e}"))
            })?,
            (None, None) => {
                return Err(AscError::Auth(format!(
                    "set {ENV_KEY_PATH} (path to AuthKey_<id>.p8) or {ENV_KEY_P8}"
                )))
            }
        };
        match lookup(ENV_ISSUER_ID) {
            Some(iss) => Self::team_key(key_id, iss, &pem),
            None => Self::individual_key(key_id, &pem),
        }
    }

    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    pub fn issuer_id(&self) -> Option<&str> {
        self.issuer_id.as_deref()
    }

    /// Mint an ES256 JWT issued at `issued_at` (unix seconds) valid for `lifetime`.
    /// Rejects lifetimes over [`MAX_TOKEN_LIFETIME`]. Never includes `scope`.
    pub fn mint_token(&self, issued_at: u64, lifetime: Duration) -> AscResult<String> {
        if lifetime > MAX_TOKEN_LIFETIME || lifetime.is_zero() {
            return Err(AscError::Invalid(format!(
                "JWT lifetime {lifetime:?} must be between 1s and {MAX_TOKEN_LIFETIME:?} (Apple rejects longer tokens)"
            )));
        }
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let header = json!({"alg": "ES256", "kid": self.key_id, "typ": "JWT"});
        let exp = issued_at + lifetime.as_secs();
        let payload = match &self.issuer_id {
            Some(iss) => json!({"iss": iss, "iat": issued_at, "exp": exp, "aud": JWT_AUDIENCE}),
            None => json!({"sub": "user", "iat": issued_at, "exp": exp, "aud": JWT_AUDIENCE}),
        };
        let signing_input = format!(
            "{}.{}",
            b64.encode(serde_json::to_vec(&header).expect("json")),
            b64.encode(serde_json::to_vec(&payload).expect("json"))
        );
        // RFC 7518 §3.4: JWS ES256 signature is the raw 64-byte R||S over SHA-256.
        let sig: Signature = self.signing_key.sign(signing_input.as_bytes());
        Ok(format!("{signing_input}.{}", b64.encode(sig.to_bytes())))
    }
}

// ---------------------------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------------------------

/// Unix-seconds clock, injectable for tests.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The system clock.
pub fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    })
}

/// Retry/backoff for individual HTTP requests.
#[derive(Debug, Clone)]
pub struct RetryPolicy {
    /// Total attempts per request (>= 1) for retryable failures (network, 5xx, 429).
    pub max_attempts: u32,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
    /// Extra attempts after HTTP 401 (token re-minted each time).
    pub unauthorized_retries: u32,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            initial_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(60),
            unauthorized_retries: 2,
        }
    }
}

impl RetryPolicy {
    fn backoff(&self, attempt: u32) -> Duration {
        let factor = 2u32.saturating_pow(attempt.saturating_sub(1).min(16));
        self.initial_backoff
            .saturating_mul(factor)
            .min(self.max_backoff)
    }
}

/// Polling schedule for processing state (defaults follow xtool PR #327: 5 s ×1.5 up to 30 s,
/// 30 min timeout; research §3).
#[derive(Debug, Clone)]
pub struct PollPolicy {
    pub initial_interval: Duration,
    pub factor: f64,
    pub max_interval: Duration,
    pub timeout: Duration,
}

impl Default for PollPolicy {
    fn default() -> Self {
        Self {
            initial_interval: Duration::from_secs(5),
            factor: 1.5,
            max_interval: Duration::from_secs(30),
            timeout: Duration::from_secs(30 * 60),
        }
    }
}

impl PollPolicy {
    fn next(&self, current: Duration) -> Duration {
        current.mul_f64(self.factor.max(1.0)).min(self.max_interval)
    }
}

/// Upload behaviour.
#[derive(Debug, Clone)]
pub struct UploadOptions {
    /// Parts sent concurrently (xtool PR #327 uses 4).
    pub max_concurrent_parts: usize,
    /// Refresh a part's presigned operation when it expires within this margin.
    pub refresh_margin: Duration,
    /// Send `sourceFileChecksums.file = {hash: <lowercase hex SHA-256>, algorithm: SHA_256}` on
    /// commit. Off by default: the hash encoding Apple expects is unverified (research §2.4).
    pub send_sha256_checksum: bool,
    /// Query `GET /v1/apps/{id}/buildUploads` for the same version/build first.
    pub precheck_duplicates: bool,
}

impl Default for UploadOptions {
    fn default() -> Self {
        Self {
            max_concurrent_parts: 4,
            refresh_margin: Duration::from_secs(60),
            send_sha256_checksum: false,
            precheck_duplicates: true,
        }
    }
}

/// All tunables of [`AscClient`].
#[derive(Clone)]
pub struct AscConfig {
    pub retry: RetryPolicy,
    pub poll: PollPolicy,
    pub upload: UploadOptions,
    pub token_lifetime: Duration,
    pub clock: Clock,
    pub request_timeout: Duration,
}

impl Default for AscConfig {
    fn default() -> Self {
        Self {
            retry: RetryPolicy::default(),
            poll: PollPolicy::default(),
            upload: UploadOptions::default(),
            token_lifetime: DEFAULT_TOKEN_LIFETIME,
            clock: system_clock(),
            request_timeout: Duration::from_secs(300),
        }
    }
}

impl fmt::Debug for AscConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AscConfig")
            .field("retry", &self.retry)
            .field("poll", &self.poll)
            .field("upload", &self.upload)
            .field("token_lifetime", &self.token_lifetime)
            .field("request_timeout", &self.request_timeout)
            .finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------------------------------------
// Domain types
// ---------------------------------------------------------------------------------------------

/// spec `#/components/schemas/Platform`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    Ios,
    MacOs,
    TvOs,
    VisionOs,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Ios => "IOS",
            Platform::MacOs => "MAC_OS",
            Platform::TvOs => "TV_OS",
            Platform::VisionOs => "VISION_OS",
        }
    }

    /// UTI for the main `ASSET` file (spec `BuildUploadFileCreateRequest.uti`): `.ipa` for
    /// iOS-family platforms, `.pkg` for macOS.
    pub fn asset_uti(self) -> &'static str {
        match self {
            Platform::MacOs => "com.apple.pkg",
            _ => "com.apple.ipa",
        }
    }
}

/// How to identify the ASC app record (which must already exist; the API cannot create apps).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppSelector {
    /// ASC app ID (numeric string).
    Id(String),
    /// Resolved with `GET /v1/apps?filter[bundleId]=...` (exact match required).
    BundleId(String),
}

/// What to upload. The version strings are required by `POST /v1/buildUploads` and must equal
/// the IPA's `CFBundleShortVersionString` / `CFBundleVersion` (the caller reads them from the
/// packaged Info.plist; this module does not unzip IPAs).
#[derive(Debug, Clone)]
pub struct BuildUploadSpec {
    pub ipa_path: PathBuf,
    pub app: AppSelector,
    pub platform: Platform,
    pub cf_bundle_short_version_string: String,
    pub cf_bundle_version: String,
}

/// Result of [`AscClient::upload_build`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildRef {
    pub app_id: String,
    pub build_upload_id: String,
    pub build_upload_file_id: String,
}

/// One presigned part from `uploadOperations[]` (spec `DeliveryFileUploadOperation`).
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadOperation {
    #[serde(default)]
    pub method: Option<String>,
    pub url: String,
    pub length: u64,
    pub offset: u64,
    #[serde(default)]
    pub request_headers: Vec<HttpHeader>,
    #[serde(default)]
    pub expiration: Option<String>,
    #[serde(default)]
    pub part_number: Option<u64>,
    #[serde(default)]
    pub entity_tag: Option<String>,
}

impl fmt::Debug for UploadOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UploadOperation")
            .field("method", &self.method)
            .field("url", &redact_url(&self.url))
            .field("offset", &self.offset)
            .field("length", &self.length)
            .field("part_number", &self.part_number)
            .field("expiration", &self.expiration)
            .finish_non_exhaustive()
    }
}

/// spec `HttpHeader`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct HttpHeader {
    pub name: String,
    pub value: String,
}

/// `assetDeliveryState` (spec `AppMediaAssetState`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct DeliveryState {
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub errors: Vec<StateDetail>,
    #[serde(default)]
    pub warnings: Vec<StateDetail>,
}

/// A `buildUploadFiles` resource.
#[derive(Debug, Clone)]
pub struct BuildUploadFile {
    pub id: String,
    pub delivery_state: DeliveryState,
    pub upload_operations: Vec<UploadOperation>,
}

/// A `buildUploads` resource (spec `BuildUpload`).
#[derive(Debug, Clone, PartialEq)]
pub struct BuildUploadStatus {
    pub id: String,
    /// `AWAITING_UPLOAD | PROCESSING | FAILED | COMPLETE`.
    pub state: String,
    pub errors: Vec<StateDetail>,
    pub warnings: Vec<StateDetail>,
    pub infos: Vec<StateDetail>,
    pub cf_bundle_short_version_string: Option<String>,
    pub cf_bundle_version: Option<String>,
    /// `relationships.build.data.id`, once Apple has created the build record.
    pub build_id: Option<String>,
}

/// A `builds` resource (subset of spec `Build.attributes`).
#[derive(Debug, Clone, PartialEq)]
pub struct BuildStatus {
    pub id: String,
    /// `PROCESSING | FAILED | INVALID | VALID`.
    pub processing_state: Option<String>,
    pub version: Option<String>,
    pub uses_non_exempt_encryption: Option<bool>,
    pub expired: Option<bool>,
}

/// Outcome of [`AscClient::wait_for_processing`].
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessedBuild {
    pub build_id: String,
    pub processing_state: String,
    pub upload_warnings: Vec<StateDetail>,
    pub upload_infos: Vec<StateDetail>,
}

/// A `betaGroups` resource (subset).
#[derive(Debug, Clone, PartialEq)]
pub struct BetaGroup {
    pub id: String,
    pub name: String,
    pub is_internal_group: Option<bool>,
    pub has_access_to_all_builds: Option<bool>,
}

/// spec `AppStoreVersionCreateRequest.attributes.releaseType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseType {
    Manual,
    AfterApproval,
    Scheduled,
}

impl ReleaseType {
    pub fn as_str(self) -> &'static str {
        match self {
            ReleaseType::Manual => "MANUAL",
            ReleaseType::AfterApproval => "AFTER_APPROVAL",
            ReleaseType::Scheduled => "SCHEDULED",
        }
    }
}

/// Input to [`AscClient::submit_for_review`].
#[derive(Debug, Clone)]
pub struct ReviewRequest {
    pub app_id: String,
    pub build_id: String,
    /// App Store version string (normally `CFBundleShortVersionString`).
    pub version_string: String,
    pub platform: Platform,
    /// Only used when the version has to be created.
    pub release_type: Option<ReleaseType>,
    /// An open (`READY_FOR_REVIEW`) review submission is reused. When it already holds other
    /// items (in-app purchases, custom product pages, ...), `false` refuses to submit them
    /// along with the version; `true` submits them too (e.g. a first in-app purchase, which
    /// must go with an app version).
    pub include_other_items: bool,
}

/// Result of [`AscClient::submit_for_review`].
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewSubmissionRef {
    pub review_submission_id: String,
    pub app_store_version_id: String,
    pub review_submission_item_id: String,
    /// `ReviewSubmission.state` after `submitted: true` (e.g. `WAITING_FOR_REVIEW`).
    pub state: Option<String>,
    pub created_version: bool,
}

/// Parsed `X-Rate-Limit` header, e.g. `user-hour-lim:3500;user-hour-rem:500;`
/// (`identifying-rate-limits`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RateLimit {
    pub hour_limit: Option<u64>,
    pub hour_remaining: Option<u64>,
}

/// Parse an `X-Rate-Limit` header value.
pub fn parse_rate_limit(value: &str) -> RateLimit {
    let mut rl = RateLimit::default();
    for part in value.split(';') {
        let mut kv = part.splitn(2, ':');
        let (Some(k), Some(v)) = (kv.next(), kv.next()) else {
            continue;
        };
        let v = v.trim().parse::<u64>().ok();
        match k.trim() {
            "user-hour-lim" => rl.hour_limit = v,
            "user-hour-rem" => rl.hour_remaining = v,
            _ => {}
        }
    }
    rl
}

/// Strip the query string and fragment from a URL (presigned URLs carry signatures there).
pub fn redact_url(url: &str) -> String {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    if end < url.len() {
        format!("{}?<redacted>", &url[..end])
    } else {
        url.to_string()
    }
}

// ---------------------------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum RetryMode {
    /// GET/PATCH/DELETE: network errors, 5xx, 429, 401.
    Idempotent,
    /// POST and commit: only 429 and 401 (request certainly not applied).
    RateLimitOnly,
}

struct Inner {
    http: reqwest::Client,
    base_url: String,
    auth: AscAuth,
    config: AscConfig,
    token: Mutex<Option<(String, u64)>>,
    rate_limit: Mutex<Option<RateLimit>>,
}

/// App Store Connect API client. Cheap to clone.
#[derive(Clone)]
pub struct AscClient {
    inner: Arc<Inner>,
}

impl fmt::Debug for AscClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AscClient")
            .field("base_url", &self.inner.base_url)
            .field("auth", &self.inner.auth)
            .finish_non_exhaustive()
    }
}

/// Minimal percent-encoding for query values (RFC 3986 unreserved characters pass through).
fn enc(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for b in v.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn str_at<'a>(v: &'a Value, ptr: &str) -> Option<&'a str> {
    v.pointer(ptr).and_then(Value::as_str)
}

fn details_at(v: &Value, ptr: &str) -> Vec<StateDetail> {
    v.pointer(ptr)
        .and_then(|x| serde_json::from_value(x.clone()).ok())
        .unwrap_or_default()
}

fn required_id(doc: &Value, what: &str) -> AscResult<String> {
    str_at(doc, "/data/id")
        .map(str::to_string)
        .ok_or_else(|| AscError::InvalidResponse(format!("{what}: response has no data.id")))
}

fn parse_build_upload(doc: &Value) -> AscResult<BuildUploadStatus> {
    let d = doc
        .get("data")
        .ok_or_else(|| AscError::InvalidResponse("buildUploads: no data".into()))?;
    Ok(BuildUploadStatus {
        id: str_at(d, "/id").unwrap_or_default().to_string(),
        state: str_at(d, "/attributes/state/state")
            .unwrap_or("UNKNOWN")
            .to_string(),
        errors: details_at(d, "/attributes/state/errors"),
        warnings: details_at(d, "/attributes/state/warnings"),
        infos: details_at(d, "/attributes/state/infos"),
        cf_bundle_short_version_string: str_at(d, "/attributes/cfBundleShortVersionString")
            .map(Into::into),
        cf_bundle_version: str_at(d, "/attributes/cfBundleVersion").map(Into::into),
        build_id: str_at(d, "/relationships/build/data/id").map(Into::into),
    })
}

fn parse_build(d: &Value) -> BuildStatus {
    BuildStatus {
        id: str_at(d, "/id").unwrap_or_default().to_string(),
        processing_state: str_at(d, "/attributes/processingState").map(Into::into),
        version: str_at(d, "/attributes/version").map(Into::into),
        uses_non_exempt_encryption: d
            .pointer("/attributes/usesNonExemptEncryption")
            .and_then(Value::as_bool),
        expired: d.pointer("/attributes/expired").and_then(Value::as_bool),
    }
}

fn parse_upload_file(doc: &Value) -> AscResult<BuildUploadFile> {
    let d = doc
        .get("data")
        .ok_or_else(|| AscError::InvalidResponse("buildUploadFiles: no data".into()))?;
    let id = str_at(d, "/id")
        .ok_or_else(|| AscError::InvalidResponse("buildUploadFiles: no id".into()))?
        .to_string();
    let delivery_state = d
        .pointer("/attributes/assetDeliveryState")
        .and_then(|x| serde_json::from_value(x.clone()).ok())
        .unwrap_or_default();
    let upload_operations = match d.pointer("/attributes/uploadOperations") {
        Some(Value::Array(_)) => {
            serde_json::from_value(d["attributes"]["uploadOperations"].clone())
                .map_err(|e| AscError::InvalidResponse(format!("uploadOperations: {e}")))?
        }
        _ => Vec::new(),
    };
    Ok(BuildUploadFile {
        id,
        delivery_state,
        upload_operations,
    })
}

/// Check that operations tile `[0, file_size)` exactly (no gap, no overlap).
pub fn validate_operations(ops: &[UploadOperation], file_size: u64) -> AscResult<()> {
    if ops.is_empty() {
        return Err(AscError::InvalidResponse(
            "reservation returned no uploadOperations".into(),
        ));
    }
    let mut sorted: Vec<(u64, u64)> = ops.iter().map(|o| (o.offset, o.length)).collect();
    sorted.sort_unstable();
    let mut next = 0u64;
    for (off, len) in sorted {
        if len == 0 {
            return Err(AscError::InvalidResponse(format!(
                "upload operation at offset {off} has length 0"
            )));
        }
        if off != next {
            return Err(AscError::InvalidResponse(format!(
                "upload operations do not tile the file: expected offset {next}, got {off}"
            )));
        }
        next = off
            .checked_add(len)
            .ok_or_else(|| AscError::InvalidResponse("upload operation range overflows".into()))?;
    }
    if next != file_size {
        return Err(AscError::InvalidResponse(format!(
            "upload operations cover {next} bytes but the file is {file_size} bytes"
        )));
    }
    Ok(())
}

/// Parse an RFC 3339 / ISO 8601 date-time (`2026-12-10T12:00:00.000Z`, `+01:00`) to unix seconds.
fn parse_rfc3339(s: &str) -> Option<u64> {
    let s = s.trim();
    let (date, rest) = s.split_once(['T', 't', ' '])?;
    let mut dp = date.splitn(3, '-');
    let y: i64 = dp.next()?.parse().ok()?;
    let mo: i64 = dp.next()?.parse().ok()?;
    let d: i64 = dp.next()?.parse().ok()?;
    let (time, offset_secs) = if let Some(t) = rest.strip_suffix(['Z', 'z']) {
        (t, 0i64)
    } else if let Some(pos) = rest.rfind(['+', '-']) {
        let (t, off) = rest.split_at(pos);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let (oh, om) = off[1..]
            .split_once(':')
            .unwrap_or((&off[1..3.min(off.len())], "0"));
        (
            t,
            sign * (oh.parse::<i64>().ok()? * 3600 + om.parse::<i64>().ok()? * 60),
        )
    } else {
        (rest, 0)
    };
    let mut tp = time.splitn(3, ':');
    let h: i64 = tp.next()?.parse().ok()?;
    let mi: i64 = tp.next()?.parse().ok()?;
    let sec: i64 = tp.next().unwrap_or("0").split('.').next()?.parse().ok()?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    // Days from civil (Howard Hinnant's algorithm).
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let t = days * 86_400 + h * 3600 + mi * 60 + sec - offset_secs;
    u64::try_from(t).ok()
}

fn transport(context: &str, e: reqwest::Error) -> AscError {
    // `without_url` keeps presigned signatures out of error messages.
    AscError::Transport {
        context: context.to_string(),
        message: e.without_url().to_string(),
    }
}

fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
}

impl AscClient {
    /// Client against `base_url` (use [`DEFAULT_BASE_URL`] in production) with default config.
    pub fn new(auth: AscAuth, base_url: impl Into<String>) -> AscResult<Self> {
        Self::with_config(auth, base_url, AscConfig::default())
    }

    pub fn with_config(
        auth: AscAuth,
        base_url: impl Into<String>,
        config: AscConfig,
    ) -> AscResult<Self> {
        if config.token_lifetime > MAX_TOKEN_LIFETIME
            || config.token_lifetime < Duration::from_secs(120)
        {
            return Err(AscError::Invalid(
                "token_lifetime must be between 2 and 20 minutes".into(),
            ));
        }
        let http = reqwest::Client::builder()
            .timeout(config.request_timeout)
            .build()
            .map_err(|e| transport("building HTTP client", e))?;
        let base_url = base_url.into().trim_end_matches('/').to_string();
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                base_url,
                auth,
                config,
                token: Mutex::new(None),
                rate_limit: Mutex::new(None),
            }),
        })
    }

    pub fn config(&self) -> &AscConfig {
        &self.inner.config
    }

    /// Last `X-Rate-Limit` seen from Apple.
    pub fn last_rate_limit(&self) -> Option<RateLimit> {
        self.inner.rate_limit.lock().unwrap().clone()
    }

    fn now(&self) -> u64 {
        (self.inner.config.clock)()
    }

    fn bearer(&self, force_new: bool) -> AscResult<String> {
        let now = self.now();
        let mut guard = self.inner.token.lock().unwrap();
        if !force_new {
            if let Some((tok, exp)) = guard.as_ref() {
                if *exp > now + 60 {
                    return Ok(tok.clone());
                }
            }
        }
        let lifetime = self.inner.config.token_lifetime;
        let tok = self.inner.auth.mint_token(now, lifetime)?;
        *guard = Some((tok.clone(), now + lifetime.as_secs()));
        Ok(tok)
    }

    async fn sleep(d: Duration) {
        if !d.is_zero() {
            tokio::time::sleep(d).await;
        }
    }

    /// Authenticated JSON:API call. Returns `None` for 204 / empty bodies.
    async fn call(
        &self,
        method: reqwest::Method,
        path_and_query: &str,
        body: Option<&Value>,
        mode: RetryMode,
    ) -> AscResult<Option<Value>> {
        let retry = &self.inner.config.retry;
        let url = format!("{}{}", self.inner.base_url, path_and_query);
        let path_only = path_and_query
            .split('?')
            .next()
            .unwrap_or(path_and_query)
            .to_string();
        let mut attempt = 0u32;
        let mut unauthorized = 0u32;
        let mut force_token = false;
        loop {
            attempt += 1;
            let token = self.bearer(force_token)?;
            force_token = false;
            let mut req = self
                .inner
                .http
                .request(method.clone(), &url)
                .bearer_auth(token)
                .header(reqwest::header::ACCEPT, "application/json");
            if let Some(b) = body {
                req = req
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .body(serde_json::to_vec(b).expect("json"));
            }
            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    let err = transport(&format!("{method} {path_only}"), e);
                    if mode == RetryMode::Idempotent && attempt < retry.max_attempts {
                        tracing::debug!(%err, attempt, "retrying App Store Connect request");
                        Self::sleep(retry.backoff(attempt)).await;
                        continue;
                    }
                    return Err(err);
                }
            };
            if let Some(rl) = resp
                .headers()
                .get("x-rate-limit")
                .and_then(|v| v.to_str().ok())
            {
                *self.inner.rate_limit.lock().unwrap() = Some(parse_rate_limit(rl));
            }
            let status = resp.status();
            let wait = retry_after(resp.headers());
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| transport(&format!("{method} {path_only}"), e))?;
            if status.is_success() {
                if bytes.is_empty() || status == reqwest::StatusCode::NO_CONTENT {
                    return Ok(None);
                }
                return serde_json::from_slice(&bytes).map(Some).map_err(|e| {
                    AscError::InvalidResponse(format!("{method} {path_only}: invalid JSON: {e}"))
                });
            }
            let code = status.as_u16();
            let retryable = match code {
                401 => {
                    unauthorized += 1;
                    force_token = true;
                    unauthorized <= retry.unauthorized_retries
                }
                429 => attempt < retry.max_attempts,
                500..=599 => mode == RetryMode::Idempotent && attempt < retry.max_attempts,
                _ => false,
            };
            if retryable {
                let delay = wait
                    .unwrap_or_else(|| retry.backoff(attempt))
                    .min(retry.max_backoff);
                tracing::debug!(
                    status = code,
                    attempt,
                    "retrying App Store Connect request after {delay:?}"
                );
                Self::sleep(delay).await;
                if code == 401 {
                    attempt -= 1; // 401 retries have their own budget
                }
                continue;
            }
            let errors = serde_json::from_slice::<Value>(&bytes)
                .ok()
                .and_then(|v| v.get("errors").cloned())
                .and_then(|e| serde_json::from_value::<Vec<AppleApiError>>(e).ok())
                .unwrap_or_default();
            return Err(AscError::Api {
                method: method.to_string(),
                path: path_only,
                status: code,
                errors,
            });
        }
    }

    async fn get(&self, path_and_query: &str) -> AscResult<Value> {
        self.call(
            reqwest::Method::GET,
            path_and_query,
            None,
            RetryMode::Idempotent,
        )
        .await?
        .ok_or_else(|| AscError::InvalidResponse(format!("GET {path_and_query}: empty body")))
    }

    async fn post(&self, path: &str, body: &Value) -> AscResult<Option<Value>> {
        self.call(
            reqwest::Method::POST,
            path,
            Some(body),
            RetryMode::RateLimitOnly,
        )
        .await
    }

    async fn patch(&self, path: &str, body: &Value) -> AscResult<Option<Value>> {
        self.call(
            reqwest::Method::PATCH,
            path,
            Some(body),
            RetryMode::Idempotent,
        )
        .await
    }

    // ----- lookups -----------------------------------------------------------------------------

    /// `GET /v1/apps?filter[bundleId]=...`; requires an exact `bundleId` match.
    pub async fn find_app_id(&self, bundle_id: &str) -> AscResult<String> {
        let doc = self
            .get(&format!("/v1/apps?filter[bundleId]={}", enc(bundle_id)))
            .await?;
        doc.get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|a| str_at(a, "/attributes/bundleId") == Some(bundle_id))
            .and_then(|a| str_at(a, "/id"))
            .map(str::to_string)
            .ok_or_else(|| {
                AscError::Invalid(format!(
                    "no App Store Connect app record with bundle ID {bundle_id}; create it in App Store Connect first \
                     (the API cannot create apps)"
                ))
            })
    }

    /// `GET /v1/apps/{id}/buildUploads` filtered by version, build number and platform.
    pub async fn list_build_uploads(
        &self,
        app_id: &str,
        short_version: &str,
        build_version: &str,
        platform: Platform,
    ) -> AscResult<Vec<BuildUploadStatus>> {
        let doc = self
            .get(&format!(
                "/v1/apps/{}/buildUploads?filter[cfBundleShortVersionString]={}&filter[cfBundleVersion]={}&filter[platform]={}",
                enc(app_id),
                enc(short_version),
                enc(build_version),
                platform.as_str()
            ))
            .await?;
        Ok(doc
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|d| parse_build_upload(&json!({"data": d})).ok())
            .collect())
    }

    /// `GET /v1/buildUploads/{id}?include=build`.
    pub async fn get_build_upload(&self, id: &str) -> AscResult<BuildUploadStatus> {
        parse_build_upload(
            &self
                .get(&format!("/v1/buildUploads/{}?include=build", enc(id)))
                .await?,
        )
    }

    /// `GET /v1/buildUploadFiles/{id}`.
    pub async fn get_build_upload_file(&self, id: &str) -> AscResult<BuildUploadFile> {
        parse_upload_file(
            &self
                .get(&format!("/v1/buildUploadFiles/{}", enc(id)))
                .await?,
        )
    }

    /// `GET /v1/builds/{id}`.
    pub async fn get_build(&self, id: &str) -> AscResult<BuildStatus> {
        let doc = self.get(&format!("/v1/builds/{}", enc(id))).await?;
        let d = doc
            .get("data")
            .ok_or_else(|| AscError::InvalidResponse("builds: no data".into()))?;
        Ok(parse_build(d))
    }

    // ----- upload ------------------------------------------------------------------------------

    /// Upload an `.ipa` (or `.pkg`) with the buildUploads flow. Returns once the file is
    /// committed; call [`AscClient::wait_for_processing`] afterwards.
    pub async fn upload_build(&self, spec: &BuildUploadSpec) -> AscResult<BuildRef> {
        let opts = &self.inner.config.upload;
        let meta = tokio::fs::metadata(&spec.ipa_path).await?;
        let file_size = meta.len();
        if !meta.is_file() || file_size == 0 {
            return Err(AscError::Invalid(format!(
                "{} is not a non-empty file",
                spec.ipa_path.display()
            )));
        }
        if spec.cf_bundle_short_version_string.trim().is_empty()
            || spec.cf_bundle_version.trim().is_empty()
        {
            return Err(AscError::Invalid(
                "CFBundleShortVersionString and CFBundleVersion are required".into(),
            ));
        }
        let file_name = spec
            .ipa_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| AscError::Invalid("upload path has no UTF-8 file name".into()))?
            .to_string();

        let app_id = match &spec.app {
            AppSelector::Id(id) => id.clone(),
            AppSelector::BundleId(b) => self.find_app_id(b).await?,
        };

        if opts.precheck_duplicates {
            let existing = self
                .list_build_uploads(
                    &app_id,
                    &spec.cf_bundle_short_version_string,
                    &spec.cf_bundle_version,
                    spec.platform,
                )
                .await?;
            // Only records Apple actually received count: an AWAITING_UPLOAD record is left
            // behind by an earlier interrupted run of ours and must not block a retry; FAILED
            // records never block either.
            if let Some(dup) = existing.iter().find(|u| {
                let same_build = match u.cf_bundle_version.as_deref() {
                    Some(v) => v == spec.cf_bundle_version,
                    None => true,
                };
                same_build && matches!(u.state.as_str(), "PROCESSING" | "COMPLETE")
            }) {
                return Err(AscError::DuplicateBuild {
                    short_version: spec.cf_bundle_short_version_string.clone(),
                    build_version: spec.cf_bundle_version.clone(),
                    existing_id: dup.id.clone(),
                    state: dup.state.clone(),
                });
            }
        }

        // spec BuildUploadCreateRequest
        let create = json!({
            "data": {
                "type": "buildUploads",
                "attributes": {
                    "cfBundleShortVersionString": spec.cf_bundle_short_version_string,
                    "cfBundleVersion": spec.cf_bundle_version,
                    "platform": spec.platform.as_str(),
                },
                "relationships": { "app": { "data": { "type": "apps", "id": app_id } } }
            }
        });
        let created = self
            .post("/v1/buildUploads", &create)
            .await?
            .ok_or_else(|| AscError::InvalidResponse("POST /v1/buildUploads: empty body".into()))?;
        let build_upload_id = required_id(&created, "POST /v1/buildUploads")?;

        // spec BuildUploadFileCreateRequest
        let reserve = json!({
            "data": {
                "type": "buildUploadFiles",
                "attributes": {
                    "assetType": "ASSET",
                    "fileName": file_name,
                    "fileSize": file_size,
                    "uti": spec.platform.asset_uti(),
                },
                "relationships": { "buildUpload": { "data": { "type": "buildUploads", "id": build_upload_id } } }
            }
        });
        let reserved = self
            .post("/v1/buildUploadFiles", &reserve)
            .await?
            .ok_or_else(|| {
                AscError::InvalidResponse("POST /v1/buildUploadFiles: empty body".into())
            })?;
        let mut file = parse_upload_file(&reserved)?;
        if file.upload_operations.is_empty() {
            file = self.get_build_upload_file(&file.id).await?;
        }
        validate_operations(&file.upload_operations, file_size)?;

        self.upload_parts(&spec.ipa_path, &file.id, file.upload_operations.clone())
            .await?;

        let checksum = if opts.send_sha256_checksum {
            Some(sha256_file_hex(&spec.ipa_path).await?)
        } else {
            None
        };
        self.commit_upload_file(&file.id, checksum.as_deref())
            .await?;

        Ok(BuildRef {
            app_id,
            build_upload_id,
            build_upload_file_id: file.id,
        })
    }

    async fn upload_parts(
        &self,
        path: &Path,
        file_id: &str,
        ops: Vec<UploadOperation>,
    ) -> AscResult<()> {
        let sem = Arc::new(tokio::sync::Semaphore::new(
            self.inner.config.upload.max_concurrent_parts.max(1),
        ));
        let mut set = tokio::task::JoinSet::new();
        for op in ops {
            let this = self.clone();
            let path = path.to_path_buf();
            let file_id = file_id.to_string();
            let sem = sem.clone();
            set.spawn(async move {
                let _permit = sem.acquire_owned().await.expect("semaphore");
                this.upload_one_part(&path, &file_id, op).await
            });
        }
        let mut first_err = None;
        while let Some(res) = set.join_next().await {
            let r = res.unwrap_or_else(|e| {
                Err(AscError::InvalidResponse(format!(
                    "upload task failed: {e}"
                )))
            });
            if let Err(e) = r {
                if first_err.is_none() {
                    first_err = Some(e);
                    set.abort_all();
                }
            }
        }
        first_err.map_or(Ok(()), Err)
    }

    async fn refresh_operation(
        &self,
        file_id: &str,
        op: &UploadOperation,
    ) -> AscResult<UploadOperation> {
        let fresh = self.get_build_upload_file(file_id).await?;
        fresh
            .upload_operations
            .into_iter()
            .find(|o| o.offset == op.offset && o.length == op.length)
            .ok_or_else(|| {
                AscError::InvalidResponse(format!(
                    "refreshed reservation has no operation for offset {} length {}",
                    op.offset, op.length
                ))
            })
    }

    async fn upload_one_part(
        &self,
        path: &Path,
        file_id: &str,
        mut op: UploadOperation,
    ) -> AscResult<()> {
        let retry = &self.inner.config.retry;
        let margin = self.inner.config.upload.refresh_margin.as_secs();
        let part = op.part_number.unwrap_or(0);
        let mut data = vec![
            0u8;
            usize::try_from(op.length)
                .map_err(|_| AscError::Invalid("part too large".into()))?
        ];
        {
            let mut f = tokio::fs::File::open(path).await?;
            f.seek(std::io::SeekFrom::Start(op.offset)).await?;
            f.read_exact(&mut data).await?;
        }
        let mut attempt = 0u32;
        let mut refreshed_for_403 = false;
        loop {
            attempt += 1;
            let expires = op.expiration.as_deref().and_then(parse_rfc3339);
            if expires.is_some_and(|e| e <= self.now() + margin) {
                tracing::debug!(part, "presigned upload operation near expiry; refreshing");
                op = self.refresh_operation(file_id, &op).await?;
            }
            let method =
                reqwest::Method::from_bytes(op.method.as_deref().unwrap_or("PUT").as_bytes())
                    .map_err(|_| {
                        AscError::InvalidResponse(format!("invalid upload method for part {part}"))
                    })?;
            // Presigned URLs are unauthenticated: no JWT, exactly Apple's requestHeaders.
            let mut req = self.inner.http.request(method, &op.url).body(data.clone());
            for h in &op.request_headers {
                req = req.header(h.name.as_str(), h.value.as_str());
            }
            match req.send().await {
                Ok(resp) if resp.status().is_success() => return Ok(()),
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    let wait = retry_after(resp.headers());
                    if status == 403 && !refreshed_for_403 {
                        // Most likely an expired signature: fetch fresh operations once.
                        refreshed_for_403 = true;
                        op = self.refresh_operation(file_id, &op).await?;
                        continue;
                    }
                    if (status >= 500 || status == 429) && attempt < retry.max_attempts {
                        Self::sleep(
                            wait.unwrap_or_else(|| retry.backoff(attempt))
                                .min(retry.max_backoff),
                        )
                        .await;
                        continue;
                    }
                    return Err(AscError::PartRejected {
                        part,
                        url: redact_url(&op.url),
                        status,
                    });
                }
                Err(e) => {
                    let err = transport(
                        &format!("upload of part {part} to {}", redact_url(&op.url)),
                        e,
                    );
                    if attempt < retry.max_attempts {
                        Self::sleep(retry.backoff(attempt)).await;
                        continue;
                    }
                    return Err(err);
                }
            }
        }
    }

    /// `PATCH /v1/buildUploadFiles/{id}` with `uploaded: true` (and an optional SHA-256 hex
    /// checksum). After an ambiguous failure (network error or 5xx) the delivery state is read
    /// before patching again; `UPLOAD_COMPLETE`/`COMPLETE` counts as committed.
    pub async fn commit_upload_file(
        &self,
        file_id: &str,
        sha256_hex: Option<&str>,
    ) -> AscResult<DeliveryState> {
        let mut attributes = json!({ "uploaded": true });
        if let Some(h) = sha256_hex {
            attributes["sourceFileChecksums"] =
                json!({ "file": { "hash": h, "algorithm": "SHA_256" } });
        }
        let body = json!({ "data": { "type": "buildUploadFiles", "id": file_id, "attributes": attributes } });
        let path = format!("/v1/buildUploadFiles/{}", enc(file_id));
        let retry = self.inner.config.retry.clone();
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            let ambiguous = match self
                .call(
                    reqwest::Method::PATCH,
                    &path,
                    Some(&body),
                    RetryMode::RateLimitOnly,
                )
                .await
            {
                Ok(doc) => {
                    let state = match doc {
                        Some(d) => parse_upload_file(&d)?.delivery_state,
                        None => DeliveryState::default(),
                    };
                    return check_delivery(file_id, state);
                }
                Err(e @ AscError::Transport { .. }) => e,
                Err(e) if e.status().is_some_and(|s| s >= 500) => e,
                Err(e) => return Err(e),
            };
            tracing::debug!(%ambiguous, "commit outcome unknown; reading delivery state");
            let current = self.get_build_upload_file(file_id).await?;
            match current.delivery_state.state.as_deref() {
                Some("UPLOAD_COMPLETE") | Some("COMPLETE") => return Ok(current.delivery_state),
                Some("FAILED") => return check_delivery(file_id, current.delivery_state),
                _ if attempt < retry.max_attempts => Self::sleep(retry.backoff(attempt)).await,
                _ => return Err(ambiguous),
            }
        }
    }

    // ----- processing --------------------------------------------------------------------------

    /// Poll the build upload (`BuildUpload.state`) and then the build (`processingState`)
    /// until the build is `VALID`. FAILED/INVALID return an error listing every
    /// `code: description` Apple reported.
    pub async fn wait_for_processing(&self, r: &BuildRef) -> AscResult<ProcessedBuild> {
        let poll = self.inner.config.poll.clone();
        let started = tokio::time::Instant::now();
        let mut interval = poll.initial_interval;
        let mut upload: Option<BuildUploadStatus> = None;
        loop {
            let upload_done = upload
                .as_ref()
                .is_some_and(|u| u.state == "COMPLETE" && u.build_id.is_some());
            if !upload_done {
                let u = self.get_build_upload(&r.build_upload_id).await?;
                if u.state == "FAILED" {
                    return Err(AscError::UploadFailed {
                        id: u.id,
                        stage: "processing",
                        state: u.state,
                        errors: u.errors,
                    });
                }
                upload = Some(u);
            }
            let u = upload.as_ref().expect("set above");
            if let Some(build_id) = &u.build_id {
                let b = self.get_build(build_id).await?;
                match b.processing_state.as_deref() {
                    Some("VALID") => {
                        return Ok(ProcessedBuild {
                            build_id: build_id.clone(),
                            processing_state: "VALID".into(),
                            upload_warnings: u.warnings.clone(),
                            upload_infos: u.infos.clone(),
                        })
                    }
                    Some(s @ ("INVALID" | "FAILED")) => {
                        // Re-read the upload record for the validation messages.
                        let latest = self.get_build_upload(&r.build_upload_id).await.ok();
                        let mut errors = latest.map(|l| l.errors).unwrap_or_default();
                        if errors.is_empty() {
                            errors = u.errors.clone();
                        }
                        return Err(AscError::BuildNotValid {
                            build_id: build_id.clone(),
                            state: s.into(),
                            errors,
                        });
                    }
                    _ => {}
                }
            }
            if started.elapsed() + interval > poll.timeout {
                return Err(AscError::Timeout {
                    what: format!(
                        "build upload {} to finish processing (last upload state {})",
                        r.build_upload_id, u.state
                    ),
                    after: poll.timeout,
                });
            }
            Self::sleep(interval).await;
            interval = poll.next(interval);
        }
    }

    // ----- export compliance / TestFlight -------------------------------------------------------

    /// `PATCH /v1/builds/{id}` with `attributes.usesNonExemptEncryption` (spec
    /// `BuildUpdateRequest`). Prefer `ITSAppUsesNonExemptEncryption` in Info.plist.
    pub async fn set_export_compliance(
        &self,
        build_id: &str,
        uses_non_exempt_encryption: bool,
    ) -> AscResult<BuildStatus> {
        let body = json!({
            "data": {
                "type": "builds",
                "id": build_id,
                "attributes": { "usesNonExemptEncryption": uses_non_exempt_encryption }
            }
        });
        let doc = self
            .patch(&format!("/v1/builds/{}", enc(build_id)), &body)
            .await?;
        Ok(doc
            .as_ref()
            .and_then(|d| d.get("data"))
            .map(parse_build)
            .unwrap_or(BuildStatus {
                id: build_id.into(),
                processing_state: None,
                version: None,
                uses_non_exempt_encryption: Some(uses_non_exempt_encryption),
                expired: None,
            }))
    }

    /// `GET /v1/betaGroups?filter[app]=...&filter[name]=...`, exact name match.
    pub async fn find_beta_group(&self, app_id: &str, name: &str) -> AscResult<Option<BetaGroup>> {
        let doc = self
            .get(&format!(
                "/v1/betaGroups?filter[app]={}&filter[name]={}",
                enc(app_id),
                enc(name)
            ))
            .await?;
        Ok(doc
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|g| str_at(g, "/attributes/name") == Some(name))
            .map(|g| BetaGroup {
                id: str_at(g, "/id").unwrap_or_default().into(),
                name: name.into(),
                is_internal_group: g
                    .pointer("/attributes/isInternalGroup")
                    .and_then(Value::as_bool),
                has_access_to_all_builds: g
                    .pointer("/attributes/hasAccessToAllBuilds")
                    .and_then(Value::as_bool),
            })
            .next())
    }

    /// `POST /v1/builds/{id}/relationships/betaGroups` (spec `BuildBetaGroupsLinkagesRequest`, 204).
    pub async fn add_to_testflight_groups(
        &self,
        build_id: &str,
        group_ids: &[&str],
    ) -> AscResult<()> {
        if group_ids.is_empty() {
            return Ok(());
        }
        let data: Vec<Value> = group_ids
            .iter()
            .map(|g| json!({ "type": "betaGroups", "id": g }))
            .collect();
        self.post(
            &format!("/v1/builds/{}/relationships/betaGroups", enc(build_id)),
            &json!({ "data": data }),
        )
        .await?;
        Ok(())
    }

    /// Single-group convenience for [`AscClient::add_to_testflight_groups`].
    pub async fn add_to_testflight_group(&self, build_id: &str, group_id: &str) -> AscResult<()> {
        self.add_to_testflight_groups(build_id, &[group_id]).await
    }

    /// "What to Test" for one locale. The build may already have a localization for it
    /// (App Store Connect can create one for the primary locale, or an earlier attempt did),
    /// so this reads `GET /v1/betaBuildLocalizations?filter[build]&filter[locale]` first and
    /// then `PATCH /v1/betaBuildLocalizations/{id}` (spec `BetaBuildLocalizationUpdateRequest`)
    /// or `POST /v1/betaBuildLocalizations` (spec `BetaBuildLocalizationCreateRequest`), the
    /// same GET-then-PATCH-or-POST as fastlane pilot's `update_localized_build_review`.
    /// Returns the localization id.
    pub async fn set_what_to_test(
        &self,
        build_id: &str,
        locale: &str,
        whats_new: &str,
    ) -> AscResult<String> {
        let existing = self
            .get(&format!(
                "/v1/betaBuildLocalizations?filter[build]={}&filter[locale]={}",
                enc(build_id),
                enc(locale)
            ))
            .await?;
        let found = existing
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|l| {
                str_at(l, "/attributes/locale").is_none_or(|x| x.eq_ignore_ascii_case(locale))
            })
            .and_then(|l| str_at(l, "/id"))
            .map(str::to_string);
        if let Some(id) = found {
            self.patch(
                &format!("/v1/betaBuildLocalizations/{}", enc(&id)),
                &json!({ "data": { "type": "betaBuildLocalizations", "id": id, "attributes": { "whatsNew": whats_new } } }),
            )
            .await?;
            return Ok(id);
        }
        let body = json!({
            "data": {
                "type": "betaBuildLocalizations",
                "attributes": { "locale": locale, "whatsNew": whats_new },
                "relationships": { "build": { "data": { "type": "builds", "id": build_id } } }
            }
        });
        let doc = self
            .post("/v1/betaBuildLocalizations", &body)
            .await?
            .ok_or_else(|| {
                AscError::InvalidResponse("betaBuildLocalizations: empty body".into())
            })?;
        required_id(&doc, "POST /v1/betaBuildLocalizations")
    }

    /// External testing: `POST /v1/betaAppReviewSubmissions` (spec
    /// `BetaAppReviewSubmissionCreateRequest`). Returns `(id, betaReviewState)`.
    pub async fn submit_for_beta_review(
        &self,
        build_id: &str,
    ) -> AscResult<(String, Option<String>)> {
        let body = json!({
            "data": {
                "type": "betaAppReviewSubmissions",
                "relationships": { "build": { "data": { "type": "builds", "id": build_id } } }
            }
        });
        let doc = self
            .post("/v1/betaAppReviewSubmissions", &body)
            .await?
            .ok_or_else(|| {
                AscError::InvalidResponse("betaAppReviewSubmissions: empty body".into())
            })?;
        let id = required_id(&doc, "POST /v1/betaAppReviewSubmissions")?;
        Ok((
            id,
            str_at(&doc, "/data/attributes/betaReviewState").map(Into::into),
        ))
    }

    // ----- App Review ---------------------------------------------------------------------------

    /// Submit a processed build for App Store review:
    /// 1. find (`GET /v1/apps/{id}/appStoreVersions?filter[versionString]&filter[platform]`) or
    ///    create (`POST /v1/appStoreVersions`) the version;
    /// 2. `PATCH /v1/appStoreVersions/{id}/relationships/build` (204);
    /// 3. reuse an open `READY_FOR_REVIEW` review submission or `POST /v1/reviewSubmissions`;
    /// 4. `POST /v1/reviewSubmissionItems` with the version;
    /// 5. `PATCH /v1/reviewSubmissions/{id}` with `submitted: true`.
    ///
    /// Missing metadata (screenshots, descriptions, age rating, ...) surfaces as Apple's
    /// 409/422 error, unchanged.
    pub async fn submit_for_review(&self, req: &ReviewRequest) -> AscResult<ReviewSubmissionRef> {
        let platform = req.platform.as_str();
        let versions = self
            .get(&format!(
                "/v1/apps/{}/appStoreVersions?filter[versionString]={}&filter[platform]={}",
                enc(&req.app_id),
                enc(&req.version_string),
                platform
            ))
            .await?;
        let existing = versions
            .get("data")
            .and_then(Value::as_array)
            .and_then(|a| {
                a.iter().find(|v| {
                    str_at(v, "/attributes/versionString") == Some(req.version_string.as_str())
                })
            })
            .and_then(|v| str_at(v, "/id"))
            .map(str::to_string);
        let (version_id, created_version) = match existing {
            Some(id) => (id, false),
            None => {
                let mut attributes =
                    json!({ "platform": platform, "versionString": req.version_string });
                if let Some(rt) = req.release_type {
                    attributes["releaseType"] = json!(rt.as_str());
                }
                let body = json!({
                    "data": {
                        "type": "appStoreVersions",
                        "attributes": attributes,
                        "relationships": { "app": { "data": { "type": "apps", "id": req.app_id } } }
                    }
                });
                let doc = self
                    .post("/v1/appStoreVersions", &body)
                    .await?
                    .ok_or_else(|| {
                        AscError::InvalidResponse("appStoreVersions: empty body".into())
                    })?;
                (required_id(&doc, "POST /v1/appStoreVersions")?, true)
            }
        };

        self.patch(
            &format!(
                "/v1/appStoreVersions/{}/relationships/build",
                enc(&version_id)
            ),
            &json!({ "data": { "type": "builds", "id": req.build_id } }),
        )
        .await?;

        let open = self
            .get(&format!(
                "/v1/reviewSubmissions?filter[app]={}&filter[state]=READY_FOR_REVIEW&filter[platform]={}",
                enc(&req.app_id),
                platform
            ))
            .await?;
        let reused = open
            .get("data")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|s| str_at(s, "/id"))
            .map(str::to_string);
        let mut existing_item = None;
        let submission_id = match reused {
            Some(id) => {
                existing_item = self
                    .check_reused_submission(&id, &version_id, req.include_other_items)
                    .await?;
                id
            }
            None => {
                let body = json!({
                    "data": {
                        "type": "reviewSubmissions",
                        "attributes": { "platform": platform },
                        "relationships": { "app": { "data": { "type": "apps", "id": req.app_id } } }
                    }
                });
                let doc = self
                    .post("/v1/reviewSubmissions", &body)
                    .await?
                    .ok_or_else(|| {
                        AscError::InvalidResponse("reviewSubmissions: empty body".into())
                    })?;
                required_id(&doc, "POST /v1/reviewSubmissions")?
            }
        };

        let item_body = json!({
            "data": {
                "type": "reviewSubmissionItems",
                "relationships": {
                    "reviewSubmission": { "data": { "type": "reviewSubmissions", "id": submission_id } },
                    "appStoreVersion": { "data": { "type": "appStoreVersions", "id": version_id } }
                }
            }
        });
        let item_id = match existing_item {
            Some(id) => id,
            None => {
                let item = self
                    .post("/v1/reviewSubmissionItems", &item_body)
                    .await?
                    .ok_or_else(|| {
                        AscError::InvalidResponse("reviewSubmissionItems: empty body".into())
                    })?;
                required_id(&item, "POST /v1/reviewSubmissionItems")?
            }
        };

        let state = self
            .change_review_submission(
                &submission_id,
                "submitted",
                SUBMITTED_STATES,
                &["READY_FOR_REVIEW"],
            )
            .await
            .inspect_err(|e| {
                tracing::warn!(
                    review_submission = %submission_id,
                    "submitting for review failed ({e}); the submission stays open with this \
                     version and a rerun reuses it (or cancel it with cancel_review_submission)"
                );
            })?;
        Ok(ReviewSubmissionRef {
            review_submission_id: submission_id,
            app_store_version_id: version_id,
            review_submission_item_id: item_id,
            state,
            created_version,
        })
    }

    /// Read the items of an open review submission that is about to be reused. Returns the id
    /// of the item that already holds `version_id` (a rerun after a failed submit), so it is
    /// not posted twice. Other items are refused unless `include_other_items`.
    async fn check_reused_submission(
        &self,
        submission_id: &str,
        version_id: &str,
        include_other_items: bool,
    ) -> AscResult<Option<String>> {
        let items = self
            .get(&format!(
                "/v1/reviewSubmissions/{}/items?include=appStoreVersion",
                enc(submission_id)
            ))
            .await?;
        let mut mine = None;
        let mut others = Vec::new();
        for it in items
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = str_at(it, "/id").unwrap_or("?").to_string();
            if str_at(it, "/relationships/appStoreVersion/data/id") == Some(version_id) {
                mine = Some(id);
                continue;
            }
            let kind = it
                .get("relationships")
                .and_then(Value::as_object)
                .and_then(|r| {
                    r.iter()
                        .find(|(_, v)| v.pointer("/data/id").is_some())
                        .map(|(k, v)| format!("{k} {}", str_at(v, "/data/id").unwrap_or("?")))
                })
                .unwrap_or_else(|| "unknown item".into());
            others.push(format!("{id} ({kind})"));
        }
        if !others.is_empty() {
            if !include_other_items {
                return Err(AscError::Invalid(format!(
                    "the open review submission {submission_id} already holds other items: {}; \
                     submitting would send them for review too. Remove them in App Store \
                     Connect, cancel the submission, or set include_other_items",
                    others.join(", ")
                )));
            }
            tracing::warn!(
                review_submission = submission_id,
                "also submitting the submission's other items: {}",
                others.join(", ")
            );
        }
        Ok(mine)
    }

    /// `PATCH /v1/reviewSubmissions/{id}` with `{attr: true}`, never blindly re-sent: after
    /// an ambiguous failure (network error or 5xx) the submission's state is read. A state in
    /// `done` counts as success, a state in `retry` re-sends, anything else returns the
    /// original error. Returns the resulting `state`.
    async fn change_review_submission(
        &self,
        submission_id: &str,
        attr: &str,
        done: &[&str],
        retry_states: &[&str],
    ) -> AscResult<Option<String>> {
        let path = format!("/v1/reviewSubmissions/{}", enc(submission_id));
        let body = json!({ "data": { "type": "reviewSubmissions", "id": submission_id, "attributes": { attr: true } } });
        let retry = self.inner.config.retry.clone();
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            let ambiguous = match self
                .call(
                    reqwest::Method::PATCH,
                    &path,
                    Some(&body),
                    RetryMode::RateLimitOnly,
                )
                .await
            {
                Ok(doc) => {
                    return Ok(doc
                        .as_ref()
                        .and_then(|d| str_at(d, "/data/attributes/state"))
                        .map(Into::into))
                }
                Err(e @ AscError::Transport { .. }) => e,
                Err(e) if e.status().is_some_and(|s| s >= 500) => e,
                Err(e) => return Err(e),
            };
            tracing::debug!(%ambiguous, attr, "review submission change outcome unknown; reading its state");
            let current = self.get(&path).await?;
            let state = str_at(&current, "/data/attributes/state").map(str::to_string);
            match state.as_deref() {
                Some(st) if done.contains(&st) => return Ok(state),
                Some(st) if retry_states.contains(&st) && attempt < retry.max_attempts => {
                    Self::sleep(retry.backoff(attempt)).await;
                }
                _ => return Err(ambiguous),
            }
        }
    }

    /// `PATCH /v1/reviewSubmissions/{id}` with `canceled: true`. After an ambiguous failure the
    /// state is read: `CANCELING` (spec `ReviewSubmission.attributes.state`) counts as done.
    pub async fn cancel_review_submission(&self, submission_id: &str) -> AscResult<Option<String>> {
        self.change_review_submission(
            submission_id,
            "canceled",
            &["CANCELING"],
            &[
                "READY_FOR_REVIEW",
                "WAITING_FOR_REVIEW",
                "UNRESOLVED_ISSUES",
            ],
        )
        .await
    }
}

/// `ReviewSubmission.state` values (spec 4.6.1 `ReviewSubmission.attributes.state` enum) that
/// mean `submitted: true` already took effect.
const SUBMITTED_STATES: &[&str] = &["WAITING_FOR_REVIEW", "IN_REVIEW", "COMPLETING", "COMPLETE"];

fn check_delivery(file_id: &str, state: DeliveryState) -> AscResult<DeliveryState> {
    if state.state.as_deref() == Some("FAILED") {
        return Err(AscError::UploadFailed {
            id: file_id.to_string(),
            stage: "file delivery",
            state: "FAILED".into(),
            errors: state.errors,
        });
    }
    Ok(state)
}

async fn sha256_file_hex(path: &Path) -> AscResult<String> {
    let mut f = tokio::fs::File::open(path).await?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_parsing() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339("2026-12-10T12:00:00.000Z"),
            Some(1_796_904_000)
        );
        assert_eq!(
            parse_rfc3339("2026-12-10T13:00:00+01:00"),
            Some(1_796_904_000)
        );
        assert_eq!(
            parse_rfc3339("2026-12-10T11:30:00-00:30"),
            Some(1_796_904_000)
        );
        assert_eq!(parse_rfc3339("garbage"), None);
    }

    #[test]
    fn rate_limit_header() {
        let rl = parse_rate_limit("user-hour-lim:3500;user-hour-rem:500;");
        assert_eq!(
            rl,
            RateLimit {
                hour_limit: Some(3500),
                hour_remaining: Some(500)
            }
        );
    }

    #[test]
    fn redaction() {
        assert_eq!(
            redact_url("https://h/p?Signature=abc"),
            "https://h/p?<redacted>"
        );
        assert_eq!(redact_url("https://h/p"), "https://h/p");
    }

    #[test]
    fn query_encoding() {
        assert_eq!(enc("com.example.app"), "com.example.app");
        assert_eq!(enc("Beta Testers&x"), "Beta%20Testers%26x");
    }
}
