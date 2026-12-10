//! A bounded log buffer fed by CDP console events and the app's stdout/stderr.
//!
//! - `Runtime.consoleAPICalled {type, args: [RemoteObject], timestamp}` (renderer `console.*`)
//! - `Log.entryAdded {entry: {source, level, text, timestamp, url?}}` (browser-side messages)
//!
//! Both timestamps are milliseconds since the Unix epoch (devtools-protocol
//! `Runtime.Timestamp`). Process names: [`PROCESS_RENDERER`] for CDP events,
//! [`PROCESS_MAIN`] for the Electron main process's stdout/stderr.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use macbox_core::{LogLine, LogQuery};
use serde_json::Value;

/// `LogLine::process` for renderer (CDP) messages.
pub const PROCESS_RENDERER: &str = "renderer";
/// `LogLine::process` for the main process's stdout/stderr.
pub const PROCESS_MAIN: &str = "main";
/// Longest message kept; longer ones are cut.
pub const MAX_MESSAGE_CHARS: usize = 16 * 1024;

/// Ring buffer of log lines with their receive time.
#[derive(Debug)]
pub struct LogBuffer {
    cap: usize,
    lines: Mutex<VecDeque<(Instant, LogLine)>>,
}

impl LogBuffer {
    /// A buffer keeping the newest `cap` lines.
    pub fn new(cap: usize) -> Self {
        LogBuffer {
            cap: cap.max(1),
            lines: Mutex::new(VecDeque::new()),
        }
    }

    /// Append a line, evicting the oldest when full.
    pub fn push(&self, mut line: LogLine) {
        line.message = truncate_chars(&line.message, MAX_MESSAGE_CHARS);
        let mut g = self.lines.lock().unwrap_or_else(|p| p.into_inner());
        while g.len() >= self.cap {
            g.pop_front();
        }
        g.push_back((Instant::now(), line));
    }

    /// Lines received in the last `query.seconds`, filtered by `query.process`, newest last, at
    /// most `query.limit`.
    pub fn query(&self, query: &LogQuery) -> Vec<LogLine> {
        let window = if query.seconds.is_finite() && query.seconds > 0.0 {
            Duration::try_from_secs_f64(query.seconds).unwrap_or(Duration::MAX)
        } else {
            Duration::ZERO
        };
        let now = Instant::now();
        let g = self.lines.lock().unwrap_or_else(|p| p.into_inner());
        let mut out: Vec<LogLine> = g
            .iter()
            .rev()
            .filter(|(t, _)| now.saturating_duration_since(*t) <= window)
            .filter(|(_, l)| {
                query
                    .process
                    .as_deref()
                    .is_none_or(|want| l.process.as_deref() == Some(want))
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

    /// Whether the buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The newest lines (any age) from `process`, newest last.
    pub fn tail(&self, process: &str, n: usize) -> Vec<String> {
        let g = self.lines.lock().unwrap_or_else(|p| p.into_inner());
        let mut v: Vec<String> = g
            .iter()
            .rev()
            .filter(|(_, l)| l.process.as_deref() == Some(process))
            .take(n)
            .map(|(_, l)| l.message.clone())
            .collect();
        v.reverse();
        v
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}… [truncated]", &s[..i]),
        None => s.to_string(),
    }
}

/// Render one `Runtime.RemoteObject` console argument.
pub fn remote_object_text(o: &Value) -> String {
    if let Some(v) = o.get("value") {
        return match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
    }
    if let Some(u) = o.get("unserializableValue").and_then(Value::as_str) {
        return u.to_string();
    }
    if let Some(d) = o.get("description").and_then(Value::as_str) {
        return d.to_string();
    }
    o.get("type")
        .and_then(Value::as_str)
        .unwrap_or("undefined")
        .to_string()
}

/// Map a CDP event to a log line, or `None` for other events.
pub fn log_line_from_event(method: &str, params: &Value) -> Option<LogLine> {
    match method {
        "Runtime.consoleAPICalled" => {
            let args = params.get("args").and_then(Value::as_array);
            let message = args
                .map(|a| {
                    a.iter()
                        .map(remote_object_text)
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            Some(LogLine {
                timestamp: params
                    .get("timestamp")
                    .and_then(Value::as_f64)
                    .and_then(format_epoch_ms),
                level: params
                    .get("type")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                process: Some(PROCESS_RENDERER.into()),
                message,
            })
        }
        "Log.entryAdded" => {
            let e = params.get("entry")?;
            let mut message = e
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if let Some(url) = e
                .get("url")
                .and_then(Value::as_str)
                .filter(|u| !u.is_empty())
            {
                message.push_str(" (");
                message.push_str(url);
                message.push(')');
            }
            Some(LogLine {
                timestamp: e
                    .get("timestamp")
                    .and_then(Value::as_f64)
                    .and_then(format_epoch_ms),
                level: e.get("level").and_then(Value::as_str).map(str::to_string),
                process: Some(PROCESS_RENDERER.into()),
                message,
            })
        }
        _ => None,
    }
}

/// Format milliseconds since the Unix epoch as RFC 3339 UTC (`2026-12-10T16:21:00.123Z`).
/// Returns `None` for negative, non-finite or absurd values.
pub fn format_epoch_ms(ms: f64) -> Option<String> {
    if !ms.is_finite() || !(0.0..=253_402_300_799_999.0).contains(&ms) {
        return None;
    }
    let total_ms = ms as i64;
    let secs = total_ms.div_euclid(1000);
    let millis = total_ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    Some(format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60
    ))
}

/// Howard Hinnant's days-from-civil inverse (proleptic Gregorian).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(p: &str, m: &str) -> LogLine {
        LogLine {
            timestamp: None,
            level: None,
            process: Some(p.into()),
            message: m.into(),
        }
    }

    #[test]
    fn ring_buffer_evicts_and_filters() {
        let b = LogBuffer::new(3);
        for i in 0..5 {
            b.push(line(
                if i % 2 == 0 { "main" } else { "renderer" },
                &i.to_string(),
            ));
        }
        assert_eq!(b.len(), 3);
        let all = b.query(&LogQuery {
            process: None,
            seconds: 60.0,
            limit: 10,
        });
        assert_eq!(
            all.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(),
            ["2", "3", "4"]
        );
        let main = b.query(&LogQuery {
            process: Some("main".into()),
            seconds: 60.0,
            limit: 10,
        });
        assert_eq!(
            main.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(),
            ["2", "4"]
        );
        let lim = b.query(&LogQuery {
            process: None,
            seconds: 60.0,
            limit: 1,
        });
        assert_eq!(lim[0].message, "4", "newest kept");
        assert!(
            b.query(&LogQuery {
                process: None,
                seconds: 0.0,
                limit: 10
            })
            .len()
                <= 3
        );
        assert!(
            b.query(&LogQuery {
                process: None,
                seconds: f64::NAN,
                limit: 10
            })
            .len()
                <= 3
        );
        assert_eq!(b.tail("main", 5), ["2", "4"]);
    }

    #[test]
    fn long_messages_truncated() {
        let b = LogBuffer::new(2);
        b.push(line("main", &"é".repeat(MAX_MESSAGE_CHARS + 10)));
        let l = &b.query(&LogQuery {
            process: None,
            seconds: 10.0,
            limit: 1,
        })[0];
        assert!(l.message.ends_with("[truncated]"));
    }

    #[test]
    fn console_event_mapping() {
        let p = json!({"type":"error","timestamp":1765383660123.0,"executionContextId":1,"args":[
            {"type":"string","value":"boom"},{"type":"number","value":3},
            {"type":"number","unserializableValue":"NaN"},
            {"type":"object","className":"Object","description":"Object","objectId":"1"},
            {"type":"undefined"}]});
        let l = log_line_from_event("Runtime.consoleAPICalled", &p).unwrap();
        assert_eq!(l.message, "boom 3 NaN Object undefined");
        assert_eq!(l.level.as_deref(), Some("error"));
        assert_eq!(l.process.as_deref(), Some("renderer"));
        assert_eq!(l.timestamp.as_deref(), Some("2025-12-10T16:21:00.123Z"));
    }

    #[test]
    fn log_entry_mapping() {
        let p = json!({"entry":{"source":"network","level":"warning","text":"Failed to load","timestamp":0.0,"url":"file:///x.png"}});
        let l = log_line_from_event("Log.entryAdded", &p).unwrap();
        assert_eq!(l.message, "Failed to load (file:///x.png)");
        assert_eq!(l.level.as_deref(), Some("warning"));
        assert_eq!(l.timestamp.as_deref(), Some("1970-01-01T00:00:00.000Z"));
        assert!(log_line_from_event("Page.loadEventFired", &json!({})).is_none());
        assert!(log_line_from_event("Log.entryAdded", &json!({})).is_none());
    }

    #[test]
    fn epoch_formatting() {
        assert_eq!(
            format_epoch_ms(951_782_400_000.0).as_deref(),
            Some("2000-02-29T00:00:00.000Z")
        );
        assert_eq!(format_epoch_ms(-1.0), None);
        assert_eq!(format_epoch_ms(f64::INFINITY), None);
    }
}
