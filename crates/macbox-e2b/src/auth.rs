//! API key resolution and secret handling.
//!
//! The key comes from exactly two places, in this order (same as the e2b CLI/SDK):
//! 1. the `E2B_API_KEY` environment variable;
//! 2. `~/.e2b/config.json`, field `projectApiKey` (written by `e2b auth login`).
//!
//! It is held in [`Secret`], whose `Debug`/`Display` print `***`, and is sent only
//! as the `X-API-KEY` header with `HeaderValue::set_sensitive(true)`.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::error::{E2bError, Result};

/// A credential that never prints. Use [`Secret::expose`] only to build a header.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wrap a credential string.
    pub fn new(value: impl Into<String>) -> Self {
        Secret(value.into())
    }

    /// The raw value. Only for building request headers.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub(crate) fn header_value(&self) -> Result<reqwest::header::HeaderValue> {
        let mut v = reqwest::header::HeaderValue::from_str(&self.0).map_err(|_| {
            E2bError::Invalid("credential contains bytes not allowed in an HTTP header".into())
        })?;
        v.set_sensitive(true);
        Ok(v)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Default config path: `$HOME/.e2b/config.json`.
pub fn default_config_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".e2b").join("config.json"))
}

/// Pure resolver: `env_value` (the content of `E2B_API_KEY`, if set) wins; otherwise
/// `projectApiKey` from the JSON file at `config_path`, if it exists.
pub fn resolve_api_key(env_value: Option<&str>, config_path: Option<&Path>) -> Result<Secret> {
    if let Some(v) = env_value.map(str::trim).filter(|v| !v.is_empty()) {
        return Ok(Secret::new(v));
    }
    let Some(path) = config_path else {
        return Err(E2bError::NoApiKey);
    };
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(E2bError::NoApiKey),
        Err(e) => {
            return Err(E2bError::Config {
                path: path.display().to_string(),
                reason: e.to_string(),
            })
        }
    };
    // Parse into a Value and pull one field; never echo file content in errors.
    let v: serde_json::Value = serde_json::from_str(&raw).map_err(|e| E2bError::Config {
        path: path.display().to_string(),
        reason: format!("not valid JSON (line {}, column {})", e.line(), e.column()),
    })?;
    match v
        .get("projectApiKey")
        .and_then(|k| k.as_str())
        .map(str::trim)
    {
        Some(k) if !k.is_empty() => Ok(Secret::new(k)),
        _ => Err(E2bError::NoApiKey),
    }
}

/// Resolve from the real environment and the default config path.
pub fn api_key_from_env() -> Result<Secret> {
    let env = std::env::var("E2B_API_KEY").ok();
    resolve_api_key(env.as_deref(), default_config_path().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "e2b_test_0123456789abcdef";

    #[test]
    fn env_wins_over_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        std::fs::write(&p, r#"{"projectApiKey":"from-file"}"#).unwrap();
        assert_eq!(resolve_api_key(Some(KEY), Some(&p)).unwrap().expose(), KEY);
        assert_eq!(
            resolve_api_key(None, Some(&p)).unwrap().expose(),
            "from-file"
        );
        assert_eq!(
            resolve_api_key(Some("  "), Some(&p)).unwrap().expose(),
            "from-file"
        );
    }

    #[test]
    fn missing_everything_is_no_api_key() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("absent.json");
        assert!(matches!(
            resolve_api_key(None, Some(&p)),
            Err(E2bError::NoApiKey)
        ));
        assert!(matches!(
            resolve_api_key(None, None),
            Err(E2bError::NoApiKey)
        ));
        std::fs::write(&p, r#"{"projectId":"x"}"#).unwrap();
        assert!(matches!(
            resolve_api_key(None, Some(&p)),
            Err(E2bError::NoApiKey)
        ));
    }

    #[test]
    fn bad_json_error_does_not_echo_content() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        std::fs::write(&p, format!("{{\"projectApiKey\": \"{KEY}\" oops")).unwrap();
        let err = resolve_api_key(None, Some(&p)).unwrap_err().to_string();
        assert!(!err.contains(KEY), "{err}");
    }

    #[test]
    fn secret_never_prints() {
        let s = Secret::new(KEY);
        assert_eq!(format!("{s}"), "***");
        assert_eq!(format!("{s:?}"), "Secret(***)");
        assert!(!format!("{:?}", Some(&s)).contains(KEY));
        assert!(s.header_value().unwrap().is_sensitive());
    }
}
