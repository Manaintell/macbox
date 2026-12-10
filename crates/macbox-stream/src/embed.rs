//! Embedding policy: who may frame `/embed`, who may connect, and how fast input may arrive.
//!
//! See [`EmbedConfig`] and [`crate::secured_router`]. The page itself is `src/embed.html`.

use std::time::{Duration, Instant};

/// Shortest accepted access token. Tokens are compared in constant time, but a short one can
/// still be guessed.
pub const MIN_TOKEN_LEN: usize = 16;
/// Longest accepted access token.
pub const MAX_TOKEN_LEN: usize = 256;
/// Default sustained input rate per WebSocket connection (events per second).
pub const DEFAULT_INPUT_RATE: f64 = 20.0;
/// Default input burst per WebSocket connection (events).
pub const DEFAULT_INPUT_BURST: f64 = 40.0;
/// Largest `fps=` a viewer may request on `/ws`.
pub const MAX_FPS: u32 = 60;

/// Which parent pages may frame `/embed` (CSP `frame-ancestors`), and which foreign `Origin`s
/// [`crate::secured_router`] accepts besides the server's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum EmbedOrigins {
    /// Same origin only (`frame-ancestors 'self'`). The default.
    #[default]
    SelfOnly,
    /// Any origin (`frame-ancestors *`). Only sensible together with a token.
    Any,
    /// These origins (`scheme://host[:port]`, lower-case, no trailing slash) plus the server's own.
    List(Vec<String>),
}

impl EmbedOrigins {
    /// Parse `--embed-origins`: `*`, or a comma-separated list of `http(s)://host[:port]`.
    ///
    /// Strict on purpose: the values end up in a `Content-Security-Policy` header, so anything
    /// that could add a directive (`;`, spaces, quotes) or a path is rejected.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let spec = spec.trim();
        if spec.is_empty() {
            return Ok(EmbedOrigins::SelfOnly);
        }
        if spec == "*" {
            return Ok(EmbedOrigins::Any);
        }
        let mut out = Vec::new();
        for raw in spec.split(',') {
            let o = raw.trim();
            if o.is_empty() {
                continue;
            }
            if o == "*" {
                return Err("'*' must be given alone, not inside a list".into());
            }
            let norm = normalize_origin(o)
                .ok_or_else(|| format!("invalid origin '{o}': expected http(s)://host[:port]"))?;
            if !out.contains(&norm) {
                out.push(norm);
            }
        }
        if out.is_empty() {
            return Ok(EmbedOrigins::SelfOnly);
        }
        Ok(EmbedOrigins::List(out))
    }

    /// True if a browser `Origin` from a foreign site is allowed (the server's own origin is
    /// always allowed by the caller).
    pub fn allows(&self, origin: &str) -> bool {
        match self {
            EmbedOrigins::SelfOnly => false,
            EmbedOrigins::Any => true,
            EmbedOrigins::List(list) => {
                let o = origin.trim().trim_end_matches('/').to_ascii_lowercase();
                list.contains(&o)
            }
        }
    }

    /// The `frame-ancestors` source list.
    pub fn frame_ancestors(&self) -> String {
        match self {
            EmbedOrigins::SelfOnly => "'self'".into(),
            EmbedOrigins::Any => "*".into(),
            EmbedOrigins::List(list) => {
                let mut s = String::from("'self'");
                for o in list {
                    s.push(' ');
                    s.push_str(o);
                }
                s
            }
        }
    }
}

/// `scheme://host[:port]` lower-cased, for http/https only; `None` if it is anything else.
fn normalize_origin(o: &str) -> Option<String> {
    let lower = o.trim_end_matches('/').to_ascii_lowercase();
    let (scheme, rest) = lower.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    if rest.is_empty() {
        return None;
    }
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']');
    if !rest.chars().all(ok) {
        return None;
    }
    // host[:port]; IPv6 hosts are bracketed.
    let host_ok = if let Some(r) = rest.strip_prefix('[') {
        match r.split_once(']') {
            Some((h, tail)) => {
                !h.is_empty()
                    && (tail.is_empty()
                        || tail.strip_prefix(':').is_some_and(|p| {
                            !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())
                        }))
            }
            None => false,
        }
    } else {
        let (h, port) = match rest.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (rest, None),
        };
        !h.is_empty()
            && !h.contains(['[', ']'])
            && port.is_none_or(|p| {
                !p.is_empty() && p.len() <= 5 && p.chars().all(|c| c.is_ascii_digit())
            })
    };
    host_ok.then(|| format!("{scheme}://{rest}"))
}

/// Access-control and input limits for [`crate::secured_router`].
#[derive(Debug, Clone, PartialEq)]
pub struct EmbedConfig {
    /// Full-access token (view and input). When set (or [`Self::view_token`] is), every route
    /// needs `?token=` or `Authorization: Bearer`.
    pub token: Option<String>,
    /// View-only token: frames yes, every input event is refused by the server.
    pub view_token: Option<String>,
    /// Who may frame `/embed`, and which foreign `Origin`s are accepted.
    pub origins: EmbedOrigins,
    /// Sustained input events per second per WebSocket connection.
    pub input_rate: f64,
    /// Input burst per WebSocket connection.
    pub input_burst: f64,
}

impl Default for EmbedConfig {
    fn default() -> Self {
        EmbedConfig {
            token: None,
            view_token: None,
            origins: EmbedOrigins::SelfOnly,
            input_rate: DEFAULT_INPUT_RATE,
            input_burst: DEFAULT_INPUT_BURST,
        }
    }
}

/// Reject tokens that are short or that need escaping in a URL query.
pub fn validate_token(token: &str) -> Result<(), String> {
    let n = token.len();
    if !(MIN_TOKEN_LEN..=MAX_TOKEN_LEN).contains(&n) {
        return Err(format!(
            "token must be {MIN_TOKEN_LEN}..={MAX_TOKEN_LEN} characters (got {n}); e.g. `openssl rand -hex 24`"
        ));
    }
    if !token
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~'))
    {
        return Err("token may contain only A-Z a-z 0-9 - _ . ~ (URL-safe)".into());
    }
    Ok(())
}

impl EmbedConfig {
    /// Check tokens and rates.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(t) = &self.token {
            validate_token(t)?;
        }
        if let Some(t) = &self.view_token {
            validate_token(t).map_err(|e| format!("view token: {e}"))?;
            if self.token.as_deref() == Some(t.as_str()) {
                return Err("the view-only token must differ from the full token".into());
            }
        }
        let rate_ok = self.input_rate.is_finite() && self.input_rate > 0.0;
        let burst_ok = self.input_burst.is_finite() && self.input_burst >= 1.0;
        if !rate_ok || !burst_ok {
            return Err("input rate must be > 0 and burst >= 1".into());
        }
        Ok(())
    }

    /// True when requests must carry a token.
    pub fn requires_token(&self) -> bool {
        self.token.is_some() || self.view_token.is_some()
    }

    /// What `presented` grants. Compares against every configured token in constant time.
    pub(crate) fn access_for(&self, presented: Option<&str>) -> Option<Access> {
        if !self.requires_token() {
            return Some(Access::Full);
        }
        let p = presented?;
        // Evaluate both comparisons so timing does not reveal which token matched.
        let full = self
            .token
            .as_deref()
            .is_some_and(|t| ct_eq(t.as_bytes(), p.as_bytes()));
        let view = self
            .view_token
            .as_deref()
            .is_some_and(|t| ct_eq(t.as_bytes(), p.as_bytes()));
        if full {
            Some(Access::Full)
        } else if view {
            Some(Access::ViewOnly)
        } else {
            None
        }
    }
}

/// What a request's credentials allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Full,
    ViewOnly,
}

/// Constant-time byte comparison (the time depends only on the lengths).
pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let n = a.len().max(b.len());
    let mut diff = (a.len() ^ b.len()) as u64;
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= u64::from(x ^ y);
    }
    std::hint::black_box(diff) == 0
}

/// Decode one `application/x-www-form-urlencoded` component (`+` is a space, `%XX` a byte).
pub(crate) fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(b[i + 1]), hex(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 3;
                        continue;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// First value of `key` in a raw query string, decoded.
pub(crate) fn query_param(query: Option<&str>, key: &str) -> Option<String> {
    query?.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        (url_decode(k) == key).then(|| url_decode(v))
    })
}

/// Token bucket limiting input events per WebSocket connection.
#[derive(Debug)]
pub(crate) struct RateLimiter {
    rate: f64,
    burst: f64,
    tokens: f64,
    last: Instant,
}

impl RateLimiter {
    pub(crate) fn new(rate: f64, burst: f64) -> Self {
        RateLimiter {
            rate,
            burst,
            tokens: burst,
            last: Instant::now(),
        }
    }

    /// Take one event's worth at `now`; false when over the limit.
    pub(crate) fn allow_at(&mut self, now: Instant) -> bool {
        let dt = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + dt * self.rate).min(self.burst);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    pub(crate) fn allow(&mut self) -> bool {
        self.allow_at(Instant::now())
    }
}

/// Minimum gap between frames for a `fps=` request; `None` for absent/invalid/0 (no cap).
pub(crate) fn fps_gap(fps: Option<&str>) -> Option<Duration> {
    let f: f64 = fps?.trim().parse().ok()?;
    if !f.is_finite() || f <= 0.0 {
        return None;
    }
    let f = f.min(f64::from(MAX_FPS));
    Some(Duration::from_secs_f64(1.0 / f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_parse() {
        assert_eq!(EmbedOrigins::parse("").unwrap(), EmbedOrigins::SelfOnly);
        assert_eq!(EmbedOrigins::parse(" * ").unwrap(), EmbedOrigins::Any);
        let l =
            EmbedOrigins::parse("https://A.com, http://b.com:8080/,https://a.com,http://[::1]:9")
                .unwrap();
        assert_eq!(
            l,
            EmbedOrigins::List(vec![
                "https://a.com".into(),
                "http://b.com:8080".into(),
                "http://[::1]:9".into()
            ])
        );
        assert_eq!(
            l.frame_ancestors(),
            "'self' https://a.com http://b.com:8080 http://[::1]:9"
        );
        assert!(l.allows("https://a.com"));
        assert!(l.allows("HTTPS://A.COM/"));
        assert!(!l.allows("https://a.com.evil"));
        assert!(!l.allows("http://a.com"));
        assert!(!l.allows("null"));
        assert!(EmbedOrigins::Any.allows("https://x.y"));
        assert!(!EmbedOrigins::SelfOnly.allows("https://x.y"));
        assert_eq!(EmbedOrigins::Any.frame_ancestors(), "*");
        assert_eq!(EmbedOrigins::SelfOnly.frame_ancestors(), "'self'");
        for bad in [
            "a.com",
            "ftp://a.com",
            "https://a.com/path",
            "https://a.com; script-src *",
            "https://a.com 'unsafe-inline'",
            "https://",
            "https://a.com:",
            "https://a.com:123456",
            "https://*.a.com",
            "https://a.com,*",
            "javascript://x",
            "https://[::1",
        ] {
            assert!(EmbedOrigins::parse(bad).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn tokens() {
        assert!(validate_token("0123456789abcdef").is_ok());
        assert!(validate_token("short").is_err());
        assert!(validate_token("0123456789abcdef&x=1").is_err());
        assert!(validate_token(&"a".repeat(257)).is_err());
        let cfg = EmbedConfig {
            token: Some("full-token-0123456789".into()),
            view_token: Some("view-token-0123456789".into()),
            ..Default::default()
        };
        assert!(cfg.validate().is_ok());
        assert_eq!(
            cfg.access_for(Some("full-token-0123456789")),
            Some(Access::Full)
        );
        assert_eq!(
            cfg.access_for(Some("view-token-0123456789")),
            Some(Access::ViewOnly)
        );
        assert_eq!(cfg.access_for(Some("full-token-012345678")), None);
        assert_eq!(cfg.access_for(Some("")), None);
        assert_eq!(cfg.access_for(None), None);
        assert_eq!(EmbedConfig::default().access_for(None), Some(Access::Full));
        let same = EmbedConfig {
            token: Some("full-token-0123456789".into()),
            view_token: Some("full-token-0123456789".into()),
            ..Default::default()
        };
        assert!(same.validate().is_err());
    }

    #[test]
    fn constant_time_eq() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"abcd"));
        assert!(!ct_eq(b"", b"a"));
        assert!(ct_eq(b"", b""));
    }

    #[test]
    fn query_parsing() {
        let q = Some("a=1&token=ab%2Dc+d&fps=5&token=second&flag");
        assert_eq!(query_param(q, "token").as_deref(), Some("ab-c d"));
        assert_eq!(query_param(q, "fps").as_deref(), Some("5"));
        assert_eq!(query_param(q, "flag").as_deref(), Some(""));
        assert_eq!(query_param(q, "nope"), None);
        assert_eq!(query_param(None, "token"), None);
        assert_eq!(url_decode("%zz%4"), "%zz%4");
        assert_eq!(url_decode("%41%"), "A%");
    }

    #[test]
    fn rate_limiter_bucket() {
        let t0 = Instant::now();
        let mut r = RateLimiter::new(10.0, 3.0);
        assert!(r.allow_at(t0));
        assert!(r.allow_at(t0));
        assert!(r.allow_at(t0));
        assert!(!r.allow_at(t0));
        // 100 ms refills one event at 10/s.
        assert!(r.allow_at(t0 + Duration::from_millis(110)));
        assert!(!r.allow_at(t0 + Duration::from_millis(110)));
        // Refill is capped at the burst.
        let later = t0 + Duration::from_secs(60);
        for _ in 0..3 {
            assert!(r.allow_at(later));
        }
        assert!(!r.allow_at(later));
    }

    #[test]
    fn fps_caps() {
        assert_eq!(fps_gap(None), None);
        assert_eq!(fps_gap(Some("0")), None);
        assert_eq!(fps_gap(Some("abc")), None);
        assert_eq!(fps_gap(Some("-3")), None);
        assert_eq!(fps_gap(Some("10")), Some(Duration::from_millis(100)));
        assert_eq!(
            fps_gap(Some("1000")),
            Some(Duration::from_secs_f64(1.0 / 60.0))
        );
    }
}
