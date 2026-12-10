//! The "capabilities" section of `macbox doctor`: vphone host capabilities
//! ([`macbox_vphone::caps`]), the accelerator `accel` resolves to, and a resource budget.
//!
//! Informational only: it never changes doctor's `ok` flag or exit code.

use std::fmt::Write as _;
use std::time::Duration;

use macbox_core::{Accel, MacboxConfig, VphoneConfig};
use macbox_vphone::caps::{self, HostCaps, KvmStatus, Recommendation};
use serde_json::{json, Value};

/// Upper bound for probing (it only reads /proc, /dev and statvfs, but never hang doctor).
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Probe the host off the async runtime, with a timeout. `None` if probing timed out or panicked.
pub async fn probe(cfg: &MacboxConfig) -> Option<HostCaps> {
    let vcfg = cfg.vphone.clone();
    match tokio::time::timeout(
        PROBE_TIMEOUT,
        tokio::task::spawn_blocking(move || caps::detect(&vcfg)),
    )
    .await
    {
        Ok(Ok(c)) => Some(c),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "host capability probe failed");
            None
        }
        Err(_) => {
            tracing::warn!("host capability probe timed out");
            None
        }
    }
}

/// JSON for the capabilities section.
pub fn to_json(vcfg: &VphoneConfig, host: Option<&HostCaps>) -> Value {
    let Some(host) = host else {
        return json!({"error": "host capability probe failed or timed out"});
    };
    let (resolved, reason) = caps::resolve_accel(vcfg, host);
    let usable = caps::require_accel(vcfg, host).map_err(|e| e.to_string());
    let rec = caps::recommend(host);
    json!({
        "host": host,
        "accel": {
            "configured": vcfg.accel,
            "resolved": resolved,
            "reason": reason,
            "usable": usable.is_ok(),
            "error": usable.err(),
        },
        "recommendation": rec,
    })
}

fn mb(v: Option<u64>) -> String {
    v.map(|m| format!("{m} MB"))
        .unwrap_or_else(|| "unknown".into())
}

fn kvm_text(k: &KvmStatus) -> String {
    match k {
        KvmStatus::Absent => "absent".into(),
        KvmStatus::NotAccessible(why) => format!("not accessible ({why})"),
        KvmStatus::PresentUnpatched => "present, without the vphone patch".into(),
        KvmStatus::VphoneReady { fast_version } => {
            format!("vphone-ready (fast path v{fast_version})")
        }
    }
}

fn accel_name(a: &Accel) -> &'static str {
    match a {
        Accel::Auto => "auto",
        Accel::Tcg => "tcg",
        Accel::Kvm => "kvm",
    }
}

/// Human-readable capabilities section.
pub fn to_text(vcfg: &VphoneConfig, host: Option<&HostCaps>) -> String {
    let mut t = String::from("capabilities (vphone host):\n");
    let Some(h) = host else {
        t.push_str("  host capability probe failed or timed out\n");
        return t;
    };
    let _ = writeln!(
        t,
        "  host: {}/{}, {} cpus, page size {}, memory {} (available {}), /dev/shm free {}",
        h.os,
        h.arch,
        h.cpus,
        h.page_size,
        mb(h.mem_total_mb),
        mb(h.mem_available_mb),
        mb(h.shm_free_mb)
    );
    let _ = writeln!(
        t,
        "  /dev/kvm: {}; /dev/vhost-vsock: {}; free disk for vm_dir: {}{}",
        kvm_text(&h.dev_kvm),
        if h.vhost_vsock { "yes" } else { "no" },
        mb(h.disk_free_mb_vm_dir),
        h.counter_hz
            .map(|hz| format!("; counter {hz} Hz"))
            .unwrap_or_default()
    );
    let (resolved, reason) = caps::resolve_accel(vcfg, h);
    let _ = writeln!(
        t,
        "  accel: configured {} -> {} ({reason})",
        accel_name(&vcfg.accel),
        accel_name(&resolved)
    );
    if let Err(e) = caps::require_accel(vcfg, h) {
        let _ = writeln!(t, "  accel problem: {e}");
    }
    let r: Recommendation = caps::recommend(h);
    let _ = writeln!(
        t,
        "  recommendation: {}, accel {}, memory_mb {}, cpus {}, tb_size_mb {}, gfx {}, ~{} MB host RAM",
        if r.feasible { "feasible" } else { "NOT feasible" },
        accel_name(&r.accel),
        r.memory_mb,
        r.cpus,
        r.tb_size_mb,
        r.gfx,
        r.estimated_host_mb
    );
    for w in &r.warnings {
        let _ = writeln!(t, "  warning: {w}");
    }
    for n in &h.notes {
        let _ = writeln!(t, "  note: {n}");
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> HostCaps {
        HostCaps {
            os: "linux".into(),
            arch: "x86_64".into(),
            page_size: 4096,
            cpus: 16,
            mem_total_mb: Some(64_000),
            mem_available_mb: Some(48_000),
            shm_free_mb: Some(32_000),
            dev_kvm: KvmStatus::Absent,
            vhost_vsock: false,
            disk_free_mb_vm_dir: Some(100_000),
            counter_hz: None,
            notes: vec!["probe note".into()],
        }
    }

    #[test]
    fn json_and_text_sections() {
        let v = VphoneConfig::default();
        let h = sample();
        let j = to_json(&v, Some(&h));
        assert_eq!(j["host"]["cpus"], 16);
        assert_eq!(j["accel"]["resolved"], "tcg");
        assert_eq!(j["accel"]["usable"], true);
        assert!(j["recommendation"]["memory_mb"].as_u64().unwrap() >= 4096);
        let t = to_text(&v, Some(&h));
        assert!(t.contains("/dev/kvm: absent"), "{t}");
        assert!(t.contains("-> tcg"), "{t}");
        assert!(t.contains("note: probe note"), "{t}");

        // An explicit kvm on a host without KVM is reported, not silently downgraded.
        let kvm = VphoneConfig {
            accel: Accel::Kvm,
            ..VphoneConfig::default()
        };
        let j = to_json(&kvm, Some(&h));
        assert_eq!(j["accel"]["usable"], false);
        assert!(j["accel"]["error"].is_string());
        assert!(to_text(&kvm, Some(&h)).contains("accel problem"));

        assert!(to_json(&v, None)["error"].is_string());
        assert!(to_text(&v, None).contains("failed"));
    }

    #[tokio::test]
    async fn probe_runs_on_this_host() {
        let c = probe(&MacboxConfig::default()).await.unwrap();
        assert!(c.cpus >= 1);
        assert_eq!(c.os, std::env::consts::OS);
    }
}
