//! Where to send requests. Mirrors `ConnectionConfig` in the e2b JS SDK
//! (`node_modules/e2b/dist/index.js`, e2b 2.67.1, `src/connectionConfig.ts` region):
//!
//! - control plane: `E2B_API_URL` or `https://api.<domain>`;
//! - domain: `E2B_DOMAIN` or `e2b.app`;
//! - envd: `E2B_SANDBOX_URL` if set; otherwise, for the domains E2B serves itself
//!   (`supportedDomains`), the shared host `https://sandbox.<domain>` with routing headers
//!   `E2b-Sandbox-Id` / `E2b-Sandbox-Port`; otherwise `https://49983-<sandboxId>.<domain>`.
//!
//! The shared host lets one HTTP connection pool serve every sandbox, which saves a TLS
//! handshake on each restore.

use std::time::Duration;

/// envd listens on this port inside every sandbox (`ConnectionConfig.envdPort`).
pub const ENVD_PORT: u16 = 49983;

/// Domains for which the JS SDK uses the shared `sandbox.<domain>` host.
pub const SHARED_HOST_DOMAINS: &[&str] = &[
    "e2b.app",
    "e2b.dev",
    "e2b.pro",
    "e2b-staging.dev",
    "e2b-tango.dev",
    "e2b-juliett.dev",
    "foxtrot-2.e2b.dev",
];

/// How to reach envd.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvdRouting {
    /// Like the SDK in Node: shared host for E2B's own domains, per-sandbox host otherwise.
    Auto,
    /// Always `https://49983-<id>.<domain>` (what the SDK does in browsers).
    Direct,
    /// Fixed base URL for every sandbox (tests, self-hosted proxies). Routing headers
    /// are still sent.
    Fixed(String),
}

/// Endpoints and timeouts.
#[derive(Debug, Clone)]
pub struct ConnectionConfig {
    pub domain: String,
    pub api_url: String,
    pub envd: EnvdRouting,
    /// Per-request timeout for control-plane calls and unary envd calls.
    pub request_timeout: Duration,
    pub user_agent: String,
}

impl Default for ConnectionConfig {
    fn default() -> Self {
        Self::for_domain("e2b.app")
    }
}

impl ConnectionConfig {
    /// Defaults for a domain.
    pub fn for_domain(domain: &str) -> Self {
        ConnectionConfig {
            domain: domain.to_string(),
            api_url: format!("https://api.{domain}"),
            envd: EnvdRouting::Auto,
            // The SDK's REQUEST_TIMEOUT_MS is 60 s; createSnapshot / create can take a few s.
            request_timeout: Duration::from_secs(60),
            user_agent: concat!("macbox-e2b/", env!("CARGO_PKG_VERSION")).to_string(),
        }
    }

    /// Read `E2B_DOMAIN`, `E2B_API_URL`, `E2B_SANDBOX_URL` like the SDK.
    pub fn from_env() -> Self {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let mut c = Self::for_domain(&var("E2B_DOMAIN").unwrap_or_else(|| "e2b.app".into()));
        if let Some(u) = var("E2B_API_URL") {
            c.api_url = u.trim_end_matches('/').to_string();
        }
        // macbox extension: force per-sandbox envd hosts (`direct`) instead of the
        // shared `sandbox.<domain>` host.
        if var("MACBOX_E2B_ENVD_ROUTING").as_deref() == Some("direct") {
            c.envd = EnvdRouting::Direct;
        }
        if let Some(u) = var("E2B_SANDBOX_URL") {
            c.envd = EnvdRouting::Fixed(u.trim_end_matches('/').to_string());
        }
        c
    }

    /// Point both the control plane and envd at one base URL (mock servers).
    pub fn local(base_url: &str) -> Self {
        let base = base_url.trim_end_matches('/').to_string();
        let mut c = Self::for_domain("localhost");
        c.api_url = base.clone();
        c.envd = EnvdRouting::Fixed(base);
        c
    }

    /// Base URL for envd of one sandbox. `sandbox_domain` is the `domain` field the
    /// API returned for that sandbox, if any.
    pub fn envd_url(&self, sandbox_id: &str, sandbox_domain: Option<&str>) -> String {
        let domain = sandbox_domain.unwrap_or(&self.domain);
        match &self.envd {
            EnvdRouting::Fixed(u) => u.clone(),
            EnvdRouting::Auto if SHARED_HOST_DOMAINS.contains(&domain) => {
                format!("https://sandbox.{domain}")
            }
            EnvdRouting::Auto | EnvdRouting::Direct => {
                format!("https://{ENVD_PORT}-{sandbox_id}.{domain}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envd_urls_match_sdk() {
        let c = ConnectionConfig::default();
        assert_eq!(c.api_url, "https://api.e2b.app");
        assert_eq!(c.envd_url("abc", None), "https://sandbox.e2b.app");
        assert_eq!(
            c.envd_url("abc", Some("other.example")),
            "https://49983-abc.other.example"
        );
        let d = ConnectionConfig {
            envd: EnvdRouting::Direct,
            ..ConnectionConfig::default()
        };
        assert_eq!(d.envd_url("abc", None), "https://49983-abc.e2b.app");
        let l = ConnectionConfig::local("http://127.0.0.1:9/");
        assert_eq!(l.api_url, "http://127.0.0.1:9");
        assert_eq!(l.envd_url("abc", None), "http://127.0.0.1:9");
    }
}
