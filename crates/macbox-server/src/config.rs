//! `macboxd.toml`: daemon configuration.
//!
//! Every field is optional. The embedded `[macbox]` table is a full [`MacboxConfig`] (the same
//! schema as `macbox.toml`) that every session starts from before per-session overrides are
//! applied.
//!
//! ```toml
//! listen = "127.0.0.1:7700"
//! data_dir = "/var/lib/macboxd"
//! allowed_build_roots = ["/srv/projects"]
//!
//! [limits]
//! max_sessions = 8
//! max_sessions_per_owner = 2
//! session_idle_timeout_secs = 1800
//!
//! [limits.max_sessions_per_backend]
//! vphone = 1
//!
//! [macbox.vphone]
//! vm_dir = "/var/lib/macbox/vphone/vm"
//! ```

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use macbox_core::{Error, MacboxConfig, Result};
use serde::{Deserialize, Serialize};

/// Top-level daemon configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    /// Address to listen on. Default `127.0.0.1:7700`. Put a TLS reverse proxy in front of
    /// anything that is not loopback.
    pub listen: SocketAddr,
    /// Root for per-session working directories (`<data_dir>/sessions/<id>`) and uploads.
    pub data_dir: PathBuf,
    /// Directories under which `POST /v1/builds` may build. Empty means builds are refused.
    pub allowed_build_roots: Vec<PathBuf>,
    /// Dotted [`MacboxConfig`] keys a client may override in `POST /v1/sessions {config}`.
    /// Keys that point at host paths or commands (`vphone.vphone_dir`, `vphone.extra_qemu_args`,
    /// `remote.host`, `sign.*`, ...) should stay out of this list: a token holder could use them
    /// to run arbitrary programs or reach other hosts.
    pub allowed_config_overrides: Vec<String>,
    /// Serve `GET /metrics` without a bearer token (for scrapers on a trusted network).
    pub public_metrics: bool,
    pub limits: Limits,
    /// Defaults for every session's backend.
    pub macbox: MacboxConfig,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            listen: SocketAddr::from(([127, 0, 0, 1], 7700)),
            data_dir: PathBuf::from("/var/lib/macboxd"),
            allowed_build_roots: Vec::new(),
            allowed_config_overrides: [
                "vphone.memory_mb",
                "vphone.cpus",
                "vphone.accel",
                "vphone.gfx",
                "vphone.snapshot",
                "vphone.boot_timeout_secs",
                "remote.simulator",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            public_metrics: false,
            limits: Limits::default(),
            macbox: MacboxConfig::default(),
        }
    }
}

/// Resource limits and timeouts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Maximum number of live sessions across all owners.
    pub max_sessions: usize,
    /// Maximum number of live sessions per owner (token label).
    pub max_sessions_per_owner: usize,
    /// Per-backend caps, e.g. `vphone = 1`: every vphone session shares the configured VM
    /// directory, QMP socket and vsock CID, so two of them would fight over one VM.
    pub max_sessions_per_backend: BTreeMap<String, usize>,
    /// Sessions with no API activity (and no request in flight) for this long are shut down
    /// and their directory deleted. 0 disables the reaper.
    pub session_idle_timeout_secs: u64,
    /// How often the reaper looks for idle sessions.
    pub reaper_interval_secs: u64,
    /// Maximum size of an uploaded app (`POST .../install`).
    pub max_upload_bytes: u64,
    /// Maximum size of any other request body (JSON).
    pub max_json_bytes: usize,
    /// Timeout for ordinary requests (status, tap, screenshot, ...).
    pub request_timeout_secs: u64,
    /// Timeout for slow requests (boot, install, session create/delete).
    pub long_request_timeout_secs: u64,
    /// Number of builds that may run at the same time; others wait queued.
    pub max_concurrent_builds: usize,
    /// Finished build jobs kept for `GET /v1/builds/{id}`; the oldest are forgotten first.
    pub max_retained_builds: usize,
    /// How long graceful shutdown waits for open connections (e.g. stream viewers) to close.
    pub shutdown_grace_secs: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_sessions: 8,
            max_sessions_per_owner: 4,
            // vphone: one shared VM. electron: each session runs an app (plus Xvfb), a few
            // hundred MB each.
            max_sessions_per_backend: BTreeMap::from([
                ("vphone".to_string(), 1),
                ("electron".to_string(), 4),
            ]),
            session_idle_timeout_secs: 30 * 60,
            reaper_interval_secs: 30,
            max_upload_bytes: 2 * 1024 * 1024 * 1024,
            max_json_bytes: 1024 * 1024,
            request_timeout_secs: 180,
            long_request_timeout_secs: 3 * 60 * 60,
            max_concurrent_builds: 2,
            max_retained_builds: 200,
            shutdown_grace_secs: 10,
        }
    }
}

impl Limits {
    /// Idle timeout, or `None` when the reaper is disabled.
    pub fn idle_timeout(&self) -> Option<Duration> {
        (self.session_idle_timeout_secs > 0)
            .then(|| Duration::from_secs(self.session_idle_timeout_secs))
    }
}

impl ServerConfig {
    /// Parse from TOML text.
    pub fn from_toml(text: &str) -> Result<Self> {
        let cfg: Self =
            toml::from_str(text).map_err(|e| Error::Config(format!("macboxd config: {e}")))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Load from a file. Environment overrides from [`MacboxConfig::apply_env`] are applied to
    /// the embedded `[macbox]` table.
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::Config(format!("cannot read {}: {e}", path.display())))?;
        let mut cfg = Self::from_toml(&text)?;
        cfg.macbox.apply_env();
        Ok(cfg)
    }

    /// Reject values that would make the daemon misbehave.
    pub fn validate(&self) -> Result<()> {
        let l = &self.limits;
        if l.max_sessions == 0 || l.max_sessions_per_owner == 0 {
            return Err(Error::Config(
                "limits.max_sessions and max_sessions_per_owner must be >= 1".into(),
            ));
        }
        if l.max_concurrent_builds == 0 {
            return Err(Error::Config(
                "limits.max_concurrent_builds must be >= 1".into(),
            ));
        }
        if l.request_timeout_secs == 0 || l.long_request_timeout_secs == 0 {
            return Err(Error::Config("request timeouts must be >= 1 second".into()));
        }
        if l.reaper_interval_secs == 0 {
            return Err(Error::Config(
                "limits.reaper_interval_secs must be >= 1".into(),
            ));
        }
        for root in &self.allowed_build_roots {
            if !root.is_absolute() {
                return Err(Error::Config(format!(
                    "allowed_build_roots entry {} must be absolute",
                    root.display()
                )));
            }
        }
        for key in &self.allowed_config_overrides {
            if key.split('.').any(str::is_empty) {
                return Err(Error::Config(format!(
                    "allowed_config_overrides: malformed key '{key}'"
                )));
            }
        }
        validate_session_config(&self.macbox).map_err(|e| match e {
            Error::Config(m) => Error::Config(format!("[macbox]: {m}")),
            other => other,
        })
    }
}

/// Largest accepted `vphone.boot_timeout_secs` (one day).
pub const MAX_BOOT_TIMEOUT_SECS: u64 = 24 * 60 * 60;
/// Accepted `vphone.memory_mb` range (256 MiB .. 1 TiB).
pub const MEMORY_MB_RANGE: std::ops::RangeInclusive<u32> = 256..=1024 * 1024;
/// Accepted `vphone.cpus` range.
pub const CPUS_RANGE: std::ops::RangeInclusive<u32> = 1..=256;
/// Accepted `vphone.tb_size_mb` range (QEMU TCG translation cache).
pub const TB_SIZE_MB_RANGE: std::ops::RangeInclusive<u32> = 1..=64 * 1024;

/// Range-check the numeric session settings a client can override, so absurd values are
/// refused with [`Error::Config`] (400) before they reach timeout arithmetic or QEMU.
pub fn validate_session_config(cfg: &MacboxConfig) -> Result<()> {
    let v = &cfg.vphone;
    if v.boot_timeout_secs == 0 || v.boot_timeout_secs > MAX_BOOT_TIMEOUT_SECS {
        return Err(Error::Config(format!(
            "vphone.boot_timeout_secs must be between 1 and {MAX_BOOT_TIMEOUT_SECS} (got {})",
            v.boot_timeout_secs
        )));
    }
    for (name, value, range) in [
        ("vphone.memory_mb", v.memory_mb, &MEMORY_MB_RANGE),
        ("vphone.cpus", v.cpus, &CPUS_RANGE),
        ("vphone.tb_size_mb", v.tb_size_mb, &TB_SIZE_MB_RANGE),
    ] {
        if !range.contains(&value) {
            return Err(Error::Config(format!(
                "{name} must be between {} and {} (got {value})",
                range.start(),
                range.end()
            )));
        }
    }
    Ok(())
}

/// Merge client-supplied `overrides` into `base`.
///
/// Every leaf in `overrides` must be listed (as a dotted path such as `vphone.memory_mb`, or a
/// prefix of one such as `vphone`) in `allowed`; anything else is rejected with
/// [`Error::Config`]. The merged result is re-validated by [`MacboxConfig`]'s own deserializer,
/// so wrong types and unknown keys are rejected too.
pub fn apply_overrides(
    base: &MacboxConfig,
    overrides: &serde_json::Value,
    allowed: &[String],
) -> Result<MacboxConfig> {
    if overrides.is_null() {
        return Ok(base.clone());
    }
    if !overrides.is_object() {
        return Err(Error::Config(
            "`config` must be a JSON object of macbox.toml sections".into(),
        ));
    }
    let mut leaves = Vec::new();
    collect_leaves(overrides, String::new(), &mut leaves);
    for leaf in &leaves {
        let ok = allowed
            .iter()
            .any(|a| leaf == a || leaf.starts_with(&format!("{a}.")));
        if !ok {
            return Err(Error::Config(format!(
                "config override '{leaf}' is not allowed by this server (allowed: {})",
                if allowed.is_empty() {
                    "none".to_string()
                } else {
                    allowed.join(", ")
                }
            )));
        }
    }
    let mut merged = serde_json::to_value(base)?;
    deep_merge(&mut merged, overrides);
    let cfg: MacboxConfig = serde_json::from_value(merged)
        .map_err(|e| Error::Config(format!("invalid config override: {e}")))?;
    validate_session_config(&cfg)
        .map_err(|e| Error::Config(format!("invalid config override: {e}")))?;
    Ok(cfg)
}

fn collect_leaves(v: &serde_json::Value, prefix: String, out: &mut Vec<String>) {
    match v.as_object() {
        Some(map) if !map.is_empty() => {
            for (k, child) in map {
                let p = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                collect_leaves(child, p, out);
            }
        }
        _ if !prefix.is_empty() => out.push(prefix),
        _ => {}
    }
}

fn deep_merge(dst: &mut serde_json::Value, src: &serde_json::Value) {
    match (dst, src) {
        (serde_json::Value::Object(d), serde_json::Value::Object(s)) => {
            for (k, v) in s {
                match d.get_mut(k) {
                    Some(slot) if slot.is_object() && v.is_object() => deep_merge(slot, v),
                    _ => {
                        d.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (d, s) => *d = s.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_and_parse() {
        let cfg = ServerConfig::from_toml("").unwrap();
        assert_eq!(cfg.listen.to_string(), "127.0.0.1:7700");
        assert_eq!(cfg.limits.max_sessions_per_backend.get("vphone"), Some(&1));
        let cfg = ServerConfig::from_toml(
            "listen = \"0.0.0.0:9000\"\nallowed_build_roots = [\"/srv\"]\n[limits]\nmax_sessions = 3\n[macbox.vphone]\ncpus = 2\n",
        )
        .unwrap();
        assert_eq!(cfg.limits.max_sessions, 3);
        assert_eq!(cfg.macbox.vphone.cpus, 2);
        assert!(ServerConfig::from_toml("bogus = 1").is_err());
        assert!(ServerConfig::from_toml("allowed_build_roots = [\"rel\"]").is_err());
        assert!(ServerConfig::from_toml("[limits]\nmax_sessions = 0").is_err());
    }

    #[test]
    fn overrides_allowlisted() {
        let base = MacboxConfig::default();
        let allowed = ServerConfig::default().allowed_config_overrides;
        let c = apply_overrides(&base, &json!({"vphone": {"cpus": 2}}), &allowed).unwrap();
        assert_eq!(c.vphone.cpus, 2);
        assert_eq!(c.vphone.memory_mb, base.vphone.memory_mb);
        // Dangerous keys are refused.
        let e = apply_overrides(
            &base,
            &json!({"vphone": {"vphone_dir": "/tmp/evil"}}),
            &allowed,
        )
        .unwrap_err();
        assert!(e.to_string().contains("vphone.vphone_dir"), "{e}");
        assert!(apply_overrides(&base, &json!({"remote": {"host": "x@y"}}), &allowed).is_err());
        // Wrong type => Config error.
        assert!(matches!(
            apply_overrides(&base, &json!({"vphone": {"cpus": "many"}}), &allowed),
            Err(Error::Config(_))
        ));
        // Prefix allow covers nested keys; unknown keys still fail via deny_unknown_fields.
        let all = vec!["vphone".to_string()];
        assert!(apply_overrides(&base, &json!({"vphone": {"bogus": 1}}), &all).is_err());
        assert!(apply_overrides(&base, &json!(5), &all).is_err());
        assert_eq!(
            apply_overrides(&base, &serde_json::Value::Null, &all).unwrap(),
            base
        );
    }

    #[test]
    fn numeric_overrides_are_range_checked() {
        let base = MacboxConfig::default();
        let allowed = ServerConfig::default().allowed_config_overrides;
        for bad in [
            json!({"vphone": {"boot_timeout_secs": u64::MAX}}),
            json!({"vphone": {"boot_timeout_secs": MAX_BOOT_TIMEOUT_SECS + 1}}),
            json!({"vphone": {"boot_timeout_secs": 0}}),
            json!({"vphone": {"memory_mb": u32::MAX}}),
            json!({"vphone": {"memory_mb": 1}}),
            json!({"vphone": {"cpus": 0}}),
            json!({"vphone": {"cpus": 100_000}}),
        ] {
            let e = apply_overrides(&base, &bad, &allowed).unwrap_err();
            assert!(matches!(e, Error::Config(_)), "{bad}: {e}");
        }
        let ok = apply_overrides(
            &base,
            &json!({"vphone": {"boot_timeout_secs": MAX_BOOT_TIMEOUT_SECS, "cpus": 8, "memory_mb": 8192}}),
            &allowed,
        )
        .unwrap();
        assert_eq!(ok.vphone.boot_timeout_secs, MAX_BOOT_TIMEOUT_SECS);
        // The operator's own [macbox] table is held to the same ranges.
        assert!(ServerConfig::from_toml("[macbox.vphone]\ncpus = 0\n").is_err());
    }
}
