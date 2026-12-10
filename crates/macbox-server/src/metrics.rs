//! Hand-rolled Prometheus metrics (text exposition format 0.0.4).
//!
//! - `macboxd_http_requests_total{method,route,status}` counter
//! - `macboxd_http_request_duration_seconds{route}` histogram
//! - `macboxd_sessions_active{backend}` gauge (filled in at render time)
//! - `macboxd_sessions_created_total`, `macboxd_sessions_reaped_total` counters
//! - `macboxd_builds{state}` gauge (filled in at render time)
//!
//! Label cardinality is bounded no matter what clients send (even unauthenticated ones):
//! routes are labelled by their matched pattern (`/v1/sessions/{id}/tap`, or `unmatched`),
//! never by the raw URI, and methods outside the standard set (HTTP allows arbitrary
//! extension tokens) are all labelled `other` (see [`method_label`]).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// Histogram bucket upper bounds in seconds.
pub const BUCKETS: &[f64] = &[
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 300.0,
];

#[derive(Default)]
struct Histogram {
    /// Non-cumulative counts per bucket; index `BUCKETS.len()` is the +Inf overflow.
    counts: Vec<u64>,
    sum: f64,
    count: u64,
}

impl Histogram {
    fn observe(&mut self, secs: f64) {
        if self.counts.is_empty() {
            self.counts = vec![0; BUCKETS.len() + 1];
        }
        let idx = BUCKETS
            .iter()
            .position(|b| secs <= *b)
            .unwrap_or(BUCKETS.len());
        self.counts[idx] += 1;
        self.sum += secs;
        self.count += 1;
    }
}

/// Process-wide metric registry.
#[derive(Default)]
pub struct Metrics {
    requests: Mutex<BTreeMap<(String, String, u16), u64>>,
    latency: Mutex<BTreeMap<String, Histogram>>,
    /// Sessions created since start.
    pub sessions_created: AtomicU64,
    /// Sessions removed by the idle reaper since start.
    pub sessions_reaped: AtomicU64,
}

impl std::fmt::Debug for Metrics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Metrics").finish_non_exhaustive()
    }
}

fn escape(v: &str) -> String {
    v.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// The `method` label for a request method: the standard methods (RFC 9110 plus `PATCH`)
/// map to themselves, anything else to `other`, so clients cannot mint new series.
pub fn method_label(method: &str) -> &'static str {
    match method {
        "GET" => "GET",
        "HEAD" => "HEAD",
        "POST" => "POST",
        "PUT" => "PUT",
        "DELETE" => "DELETE",
        "CONNECT" => "CONNECT",
        "OPTIONS" => "OPTIONS",
        "TRACE" => "TRACE",
        "PATCH" => "PATCH",
        _ => "other",
    }
}

impl Metrics {
    /// Record one finished HTTP request. `method` is normalised with [`method_label`];
    /// `route` must already be a bounded label (a matched route pattern).
    pub fn observe_request(&self, method: &str, route: &str, status: u16, elapsed: Duration) {
        if let Ok(mut m) = self.requests.lock() {
            *m.entry((method_label(method).to_string(), route.to_string(), status))
                .or_default() += 1;
        }
        if let Ok(mut h) = self.latency.lock() {
            h.entry(route.to_string())
                .or_default()
                .observe(elapsed.as_secs_f64());
        }
    }

    /// Render all metrics. `sessions` is (backend, count); `builds` is (state, count).
    pub fn render(&self, sessions: &[(String, usize)], builds: &[(&'static str, usize)]) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "# HELP macboxd_http_requests_total HTTP requests by method, route and status."
        );
        let _ = writeln!(out, "# TYPE macboxd_http_requests_total counter");
        if let Ok(m) = self.requests.lock() {
            for ((method, route, status), n) in m.iter() {
                let _ = writeln!(
                    out,
                    "macboxd_http_requests_total{{method=\"{}\",route=\"{}\",status=\"{status}\"}} {n}",
                    escape(method),
                    escape(route)
                );
            }
        }
        let _ = writeln!(
            out,
            "# HELP macboxd_http_request_duration_seconds HTTP request latency by route."
        );
        let _ = writeln!(
            out,
            "# TYPE macboxd_http_request_duration_seconds histogram"
        );
        if let Ok(h) = self.latency.lock() {
            for (route, hist) in h.iter() {
                let r = escape(route);
                let mut cum = 0u64;
                for (i, le) in BUCKETS.iter().enumerate() {
                    cum += hist.counts.get(i).copied().unwrap_or(0);
                    let _ = writeln!(out, "macboxd_http_request_duration_seconds_bucket{{route=\"{r}\",le=\"{le}\"}} {cum}");
                }
                let _ = writeln!(
                    out,
                    "macboxd_http_request_duration_seconds_bucket{{route=\"{r}\",le=\"+Inf\"}} {}",
                    hist.count
                );
                let _ = writeln!(
                    out,
                    "macboxd_http_request_duration_seconds_sum{{route=\"{r}\"}} {}",
                    hist.sum
                );
                let _ = writeln!(
                    out,
                    "macboxd_http_request_duration_seconds_count{{route=\"{r}\"}} {}",
                    hist.count
                );
            }
        }
        let _ = writeln!(
            out,
            "# HELP macboxd_sessions_active Live device sessions by backend."
        );
        let _ = writeln!(out, "# TYPE macboxd_sessions_active gauge");
        for (backend, n) in sessions {
            let _ = writeln!(
                out,
                "macboxd_sessions_active{{backend=\"{}\"}} {n}",
                escape(backend)
            );
        }
        let _ = writeln!(
            out,
            "# HELP macboxd_sessions_created_total Sessions created since start."
        );
        let _ = writeln!(out, "# TYPE macboxd_sessions_created_total counter");
        let _ = writeln!(
            out,
            "macboxd_sessions_created_total {}",
            self.sessions_created.load(Ordering::Relaxed)
        );
        let _ = writeln!(
            out,
            "# HELP macboxd_sessions_reaped_total Sessions removed by the idle reaper."
        );
        let _ = writeln!(out, "# TYPE macboxd_sessions_reaped_total counter");
        let _ = writeln!(
            out,
            "macboxd_sessions_reaped_total {}",
            self.sessions_reaped.load(Ordering::Relaxed)
        );
        let _ = writeln!(out, "# HELP macboxd_builds Retained build jobs by state.");
        let _ = writeln!(out, "# TYPE macboxd_builds gauge");
        for (state, n) in builds {
            let _ = writeln!(out, "macboxd_builds{{state=\"{state}\"}} {n}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_buckets() {
        let m = Metrics::default();
        m.observe_request("GET", "/a", 200, Duration::from_millis(3));
        m.observe_request("GET", "/a", 200, Duration::from_millis(70));
        m.observe_request("GET", "/a", 500, Duration::from_secs(1000));
        let s = m.render(&[("vphone".into(), 1)], &[("running", 2)]);
        assert!(
            s.contains("macboxd_http_requests_total{method=\"GET\",route=\"/a\",status=\"200\"} 2"),
            "{s}"
        );
        assert!(
            s.contains("macboxd_http_request_duration_seconds_bucket{route=\"/a\",le=\"0.005\"} 1")
        );
        assert!(
            s.contains("macboxd_http_request_duration_seconds_bucket{route=\"/a\",le=\"0.1\"} 2")
        );
        assert!(
            s.contains("macboxd_http_request_duration_seconds_bucket{route=\"/a\",le=\"300\"} 2")
        );
        assert!(
            s.contains("macboxd_http_request_duration_seconds_bucket{route=\"/a\",le=\"+Inf\"} 3")
        );
        assert!(s.contains("macboxd_http_request_duration_seconds_count{route=\"/a\"} 3"));
        assert!(s.contains("macboxd_sessions_active{backend=\"vphone\"} 1"));
        assert!(s.contains("macboxd_builds{state=\"running\"} 2"));
        assert_eq!(escape("a\"b\\"), "a\\\"b\\\\");
    }

    #[test]
    fn extension_methods_share_one_label() {
        assert_eq!(method_label("GET"), "GET");
        assert_eq!(method_label("PATCH"), "PATCH");
        assert_eq!(method_label("get"), "other");
        let m = Metrics::default();
        for i in 0..100 {
            m.observe_request(&format!("FOO{i}"), "unmatched", 404, Duration::ZERO);
        }
        assert_eq!(m.requests.lock().unwrap().len(), 1);
        let s = m.render(&[], &[]);
        assert!(
            s.contains("macboxd_http_requests_total{method=\"other\",route=\"unmatched\",status=\"404\"} 100"),
            "{s}"
        );
        assert!(!s.contains("FOO"));
    }
}
