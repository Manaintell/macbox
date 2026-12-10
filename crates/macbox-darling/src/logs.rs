//! Bounded ring buffer of app stdout/stderr lines, queried by `DeviceBackend::logs`.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use macbox_core::{LogLine, LogQuery};

/// Longest message kept (in chars); longer lines are cut.
pub const MAX_MESSAGE_CHARS: usize = 16 * 1024;

/// Ring buffer of log lines with their receive time.
#[derive(Debug)]
pub struct LogBuffer {
    cap: usize,
    lines: Mutex<VecDeque<(Instant, LogLine)>>,
}

impl LogBuffer {
    /// Keep the newest `cap` lines (at least 1).
    pub fn new(cap: usize) -> Self {
        LogBuffer {
            cap: cap.max(1),
            lines: Mutex::new(VecDeque::new()),
        }
    }

    /// Append a line from `process` on `stream` ("stdout"/"stderr"/"macbox"), stamped now.
    pub fn push_line(&self, process: &str, stream: &str, message: &str) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| format!("{:.3}", d.as_secs_f64()))
            .ok();
        self.push(LogLine {
            timestamp: ts,
            level: Some(stream.to_string()),
            process: Some(process.to_string()),
            message: truncate_chars(message, MAX_MESSAGE_CHARS),
        });
    }

    /// Append a line, evicting the oldest when full.
    pub fn push(&self, line: LogLine) {
        self.push_at(Instant::now(), line);
    }

    fn push_at(&self, at: Instant, line: LogLine) {
        let mut g = self.lines.lock().unwrap_or_else(|p| p.into_inner());
        while g.len() >= self.cap {
            g.pop_front();
        }
        g.push_back((at, line));
    }

    /// Lines received in the last `query.seconds` (a look-back window; `<= 0` or NaN means
    /// "everything buffered"), whose process name contains `query.process` (case-insensitive
    /// substring), newest last, at most `query.limit`.
    pub fn query(&self, query: &LogQuery) -> Vec<LogLine> {
        self.query_at(Instant::now(), query)
    }

    fn query_at(&self, now: Instant, query: &LogQuery) -> Vec<LogLine> {
        let window = if query.seconds.is_finite() && query.seconds > 0.0 {
            Some(Duration::try_from_secs_f64(query.seconds).unwrap_or(Duration::MAX))
        } else {
            None
        };
        let want = query
            .process
            .as_deref()
            .map(str::to_lowercase)
            .filter(|w| !w.is_empty());
        let g = self.lines.lock().unwrap_or_else(|p| p.into_inner());
        let mut out: Vec<LogLine> = g
            .iter()
            .rev()
            .filter(|(t, _)| window.is_none_or(|w| now.saturating_duration_since(*t) <= w))
            .filter(|(_, l)| {
                want.as_deref().is_none_or(|w| {
                    l.process
                        .as_deref()
                        .is_some_and(|p| p.to_lowercase().contains(w))
                })
            })
            .take(query.limit)
            .map(|(_, l)| l.clone())
            .collect();
        out.reverse();
        out
    }

    /// Number of buffered lines.
    pub fn len(&self) -> usize {
        self.lines.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    /// True if nothing is buffered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub(crate) fn truncate_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}… [truncated]", &s[..i]),
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(process: Option<&str>, seconds: f64, limit: usize) -> LogQuery {
        LogQuery {
            process: process.map(String::from),
            seconds,
            limit,
        }
    }

    #[test]
    fn ring_evicts_oldest() {
        let b = LogBuffer::new(3);
        for i in 0..5 {
            b.push_line("App", "stdout", &format!("l{i}"));
        }
        let all = b.query(&q(None, 0.0, 100));
        assert_eq!(
            all.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(),
            ["l2", "l3", "l4"]
        );
        assert_eq!(b.len(), 3);
        assert_eq!(all[0].level.as_deref(), Some("stdout"));
        assert!(all[0].timestamp.is_some());
    }

    #[test]
    fn filters_by_process_substring_window_and_limit() {
        let b = LogBuffer::new(100);
        let now = Instant::now();
        let old = now.checked_sub(Duration::from_secs(30)).unwrap_or(now);
        let line = |p: &str, m: &str| LogLine {
            timestamp: None,
            level: None,
            process: Some(p.into()),
            message: m.into(),
        };
        b.push_at(old, line("MacboxHello", "old"));
        b.push_at(now, line("MacboxHello", "new"));
        b.push_at(now, line("Other", "other"));
        b.push_at(now, line("MacboxHello", "newer"));
        let r = b.query_at(now, &q(Some("hello"), 5.0, 100));
        assert_eq!(
            r.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(),
            ["new", "newer"]
        );
        let r = b.query_at(now, &q(None, 60.0, 2));
        assert_eq!(
            r.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(),
            ["other", "newer"]
        );
        assert_eq!(b.query_at(now, &q(Some("nope"), 0.0, 10)).len(), 0);
        assert_eq!(b.query_at(now, &q(Some(""), f64::NAN, 10)).len(), 4);
    }

    #[test]
    fn truncates_long_lines() {
        let b = LogBuffer::new(2);
        b.push_line("p", "stderr", &"é".repeat(MAX_MESSAGE_CHARS + 5));
        let l = &b.query(&q(None, 0.0, 1))[0];
        assert!(l.message.ends_with("[truncated]"));
    }
}
