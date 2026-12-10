//! Parsers for `xcrun simctl` output and argv builders for the commands we issue.

use std::collections::BTreeMap;

use macbox_core::{Error, LogLine, Result};
use serde::Deserialize;

/// One simulator device from `xcrun simctl list devices --json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimDevice {
    /// Device UDID.
    pub udid: String,
    /// Display name, e.g. "iPhone 15".
    pub name: String,
    /// e.g. "Booted", "Shutdown", "Booting", "Shutting Down".
    pub state: String,
    /// `isAvailable` (or legacy `availability == "(available)"`).
    pub is_available: bool,
    /// Runtime identifier the device belongs to, e.g.
    /// `com.apple.CoreSimulator.SimRuntime.iOS-18-2`.
    pub runtime: String,
}

impl SimDevice {
    /// `state == "Booted"`.
    pub fn is_booted(&self) -> bool {
        self.state == "Booted"
    }

    /// `(platform, version)` parsed from the runtime id, e.g. `("iOS", [18, 2])`.
    pub fn runtime_version(&self) -> (String, Vec<u32>) {
        parse_runtime(&self.runtime)
    }

    fn is_ios(&self) -> bool {
        self.runtime_version().0.eq_ignore_ascii_case("ios")
    }
}

#[derive(Deserialize)]
struct RawList {
    devices: BTreeMap<String, Vec<RawDevice>>,
}

#[derive(Deserialize)]
struct RawDevice {
    udid: String,
    name: String,
    state: String,
    /// Present in current Xcode.
    #[serde(rename = "isAvailable")]
    is_available: Option<bool>,
    /// Older Xcode (<10.1) reported `"availability": "(available)"` instead.
    availability: Option<String>,
}

/// Parse `xcrun simctl list devices --json`: `{"devices": {"<runtime id>": [{udid, name,
/// state, isAvailable, ...}, ...]}}`. Devices are returned grouped by runtime (sorted by key).
pub fn parse_device_list(json: &str) -> Result<Vec<SimDevice>> {
    let raw: RawList = serde_json::from_str(json).map_err(|e| {
        Error::protocol(format!(
            "cannot parse `simctl list devices --json` output: {e}"
        ))
    })?;
    let mut out = Vec::new();
    for (runtime, devices) in raw.devices {
        for d in devices {
            let is_available = match (d.is_available, d.availability.as_deref()) {
                (Some(v), _) => v,
                (None, Some(a)) => a.contains("(available)"),
                (None, None) => true,
            };
            out.push(SimDevice {
                udid: d.udid,
                name: d.name,
                state: d.state,
                is_available,
                runtime: runtime.clone(),
            });
        }
    }
    Ok(out)
}

/// Split a runtime id into platform and numeric version.
/// `com.apple.CoreSimulator.SimRuntime.iOS-18-2` -> `("iOS", [18, 2])`; the legacy
/// `iOS 12.1` key form is accepted too.
pub fn parse_runtime(runtime: &str) -> (String, Vec<u32>) {
    let tail = runtime
        .rsplit_once("SimRuntime.")
        .map(|(_, t)| t)
        .unwrap_or(runtime);
    let mut parts = tail.split(['-', ' ', '.']).filter(|p| !p.is_empty());
    let platform = parts.next().unwrap_or_default().to_string();
    let version = parts.map_while(|p| p.parse::<u32>().ok()).collect();
    (platform, version)
}

/// Does `s` look like a simulator UDID (`8-4-4-4-12` hex)?
pub fn is_udid(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Rank: booted first, then iOS runtimes, then newest runtime version.
fn rank(d: &SimDevice) -> (bool, bool, Vec<u32>) {
    (d.is_booted(), d.is_ios(), d.runtime_version().1)
}

/// Choose the device to drive.
///
/// - `Some(udid)`: that exact device.
/// - `Some(name)`: an available device with that exact name, preferring a booted one, then
///   the newest iOS runtime.
/// - `None`: the first booted device (preferring iOS / newest runtime); if none is booted, an
///   available iPhone on the newest iOS runtime. (No device is created.)
pub fn select_device(devices: &[SimDevice], simulator: Option<&str>) -> Result<SimDevice> {
    let best = |it: Vec<&SimDevice>| it.into_iter().max_by_key(|d| rank(d)).cloned();
    match simulator.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) if is_udid(s) => devices
            .iter()
            .find(|d| d.udid.eq_ignore_ascii_case(s))
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("no simulator with UDID {s} (see `xcrun simctl list devices`)"))),
        Some(name) => best(devices.iter().filter(|d| d.is_available && d.name == name).collect()).ok_or_else(|| {
            let mut names: Vec<&str> = devices.iter().filter(|d| d.is_available).map(|d| d.name.as_str()).collect();
            names.sort_unstable();
            names.dedup();
            Error::NotFound(format!(
                "no available simulator named '{name}'. Available: [{}]. Create one with `xcrun simctl create`.",
                names.join(", ")
            ))
        }),
        None => best(devices.iter().filter(|d| d.is_available && d.is_booted()).collect())
            .or_else(|| {
                best(devices.iter().filter(|d| d.is_available && d.is_ios() && d.name.starts_with("iPhone")).collect())
            })
            .ok_or_else(|| {
                Error::NotFound(
                    "no booted simulator and no available iPhone simulator; set remote.simulator or create one with \
                     `xcrun simctl create`"
                        .into(),
                )
            }),
    }
}

#[derive(Deserialize)]
struct RawLogEvent {
    timestamp: Option<String>,
    #[serde(rename = "messageType")]
    message_type: Option<String>,
    #[serde(rename = "eventMessage")]
    event_message: Option<String>,
    #[serde(rename = "processImagePath")]
    process_image_path: Option<String>,
    #[serde(rename = "eventType")]
    event_type: Option<String>,
    /// Only present on the trailing end-of-stream record.
    finished: Option<serde_json::Value>,
}

/// Parse `log show --style ndjson` output into [`LogLine`]s, keeping the last `limit`.
///
/// Per log(1), each event is one JSON object per line and a trailing record carrying a
/// `"finished"` field marks the end; that record, blank lines, non-JSON lines and non-`logEvent`
/// events (activities, signposts, ...) are skipped. The process name is the basename of
/// `processImagePath`.
pub fn parse_log_ndjson(text: &str, limit: usize) -> Vec<LogLine> {
    let mut lines: Vec<LogLine> = text
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            if !l.starts_with('{') {
                return None;
            }
            let ev: RawLogEvent = serde_json::from_str(l).ok()?;
            if ev.finished.is_some() {
                return None;
            }
            if ev.event_type.as_deref().is_some_and(|t| t != "logEvent") {
                return None;
            }
            let message = ev.event_message?;
            let process = ev
                .process_image_path
                .as_deref()
                .and_then(|p| p.rsplit('/').next())
                .filter(|p| !p.is_empty())
                .map(str::to_string);
            Some(LogLine {
                timestamp: ev.timestamp,
                level: ev.message_type,
                process,
                message,
            })
        })
        .collect();
    if lines.len() > limit {
        lines.drain(..lines.len() - limit);
    }
    lines
}

/// NSPredicate string literal escaping for `process == "<name>"`.
pub fn process_predicate(process: &str) -> String {
    let escaped = process.replace('\\', "\\\\").replace('"', "\\\"");
    format!("process == \"{escaped}\"")
}

/// argv for `xcrun simctl <args...>`.
pub fn simctl<I, S>(args: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut v = vec!["xcrun".to_string(), "simctl".to_string()];
    v.extend(args.into_iter().map(Into::into));
    v
}

/// argv for fetching logs from inside the simulator:
/// `xcrun simctl spawn <udid> log show --last <N> --style ndjson [--predicate 'process == "X"']`.
/// `--last` without a suffix is seconds per log(1); `seconds` is rounded up to at least 1.
pub fn log_show_argv(udid: &str, seconds: f64, process: Option<&str>) -> Vec<String> {
    let secs = if seconds.is_finite() {
        seconds.ceil().clamp(1.0, 86_400.0) as u64
    } else {
        1
    };
    let mut v = simctl(["spawn", udid, "log", "show", "--last"]);
    v.push(secs.to_string());
    v.extend(["--style".to_string(), "ndjson".to_string()]);
    if let Some(p) = process.filter(|p| !p.is_empty()) {
        v.push("--predicate".into());
        v.push(process_predicate(p));
    }
    v
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Shape of `xcrun simctl list devices --json` from Xcode 15/16 (extra keys included).
    pub(crate) const LIST_JSON: &str = r#"{
  "devices" : {
    "com.apple.CoreSimulator.SimRuntime.iOS-17-5" : [
      {
        "lastBootedAt" : "2024-06-01T10:00:00Z",
        "dataPath" : "/Users/me/Library/Developer/CoreSimulator/Devices/11111111-1111-1111-1111-111111111111/data",
        "dataPathSize" : 1000,
        "logPath" : "/Users/me/Library/Logs/CoreSimulator/11111111-1111-1111-1111-111111111111",
        "udid" : "11111111-1111-1111-1111-111111111111",
        "isAvailable" : true,
        "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-15",
        "state" : "Shutdown",
        "name" : "iPhone 15"
      }
    ],
    "com.apple.CoreSimulator.SimRuntime.iOS-18-2" : [
      {
        "dataPath" : "/x",
        "dataPathSize" : 0,
        "logPath" : "/y",
        "udid" : "22222222-2222-2222-2222-222222222222",
        "isAvailable" : true,
        "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-15",
        "state" : "Shutdown",
        "name" : "iPhone 15"
      },
      {
        "dataPath" : "/x",
        "dataPathSize" : 0,
        "logPath" : "/y",
        "udid" : "33333333-3333-3333-3333-333333333333",
        "isAvailable" : true,
        "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPad-Pro",
        "state" : "Shutdown",
        "name" : "iPad Pro (11-inch)"
      },
      {
        "dataPath" : "/x",
        "dataPathSize" : 0,
        "logPath" : "/y",
        "udid" : "44444444-4444-4444-4444-444444444444",
        "isAvailable" : false,
        "availabilityError" : "runtime profile not found",
        "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-16",
        "state" : "Shutdown",
        "name" : "iPhone 16"
      }
    ],
    "com.apple.CoreSimulator.SimRuntime.watchOS-11-2" : [
      {
        "udid" : "55555555-5555-5555-5555-555555555555",
        "isAvailable" : true,
        "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.Apple-Watch-Series-10-46mm",
        "state" : "Shutdown",
        "name" : "Apple Watch Series 10 (46mm)"
      }
    ]
  }
}"#;

    /// [`LIST_JSON`] with the given device's `state` replaced.
    pub(crate) fn list_with_state(udid: &str, state: &str) -> String {
        let mut v: serde_json::Value = serde_json::from_str(LIST_JSON).unwrap();
        for devices in v["devices"].as_object_mut().unwrap().values_mut() {
            for d in devices.as_array_mut().unwrap() {
                if d["udid"] == udid {
                    d["state"] = state.into();
                }
            }
        }
        v.to_string()
    }

    pub(crate) fn with_booted(udid: &str) -> String {
        list_with_state(udid, "Booted")
    }

    #[test]
    fn parses_device_list() {
        let devs = parse_device_list(LIST_JSON).unwrap();
        assert_eq!(devs.len(), 5);
        let d = &devs[0];
        assert_eq!(d.udid, "11111111-1111-1111-1111-111111111111");
        assert_eq!(d.name, "iPhone 15");
        assert_eq!(d.state, "Shutdown");
        assert!(d.is_available);
        assert_eq!(d.runtime, "com.apple.CoreSimulator.SimRuntime.iOS-17-5");
        assert!(
            !devs
                .iter()
                .find(|d| d.name == "iPhone 16")
                .unwrap()
                .is_available
        );
        assert!(parse_device_list("not json").is_err());
        assert!(parse_device_list("{}").is_err());
    }

    #[test]
    fn legacy_availability() {
        let j = r#"{"devices":{"iOS 12.1":[{"state":"Booted","availability":"(available)","name":"iPhone X","udid":"AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA"},
            {"state":"Shutdown","availability":"(unavailable, runtime profile not found)","name":"iPhone 5","udid":"BBBBBBBB-AAAA-AAAA-AAAA-AAAAAAAAAAAA"}]}}"#;
        let devs = parse_device_list(j).unwrap();
        assert!(devs[0].is_available && devs[0].is_booted());
        assert!(!devs[1].is_available);
        assert_eq!(devs[0].runtime_version(), ("iOS".to_string(), vec![12, 1]));
    }

    #[test]
    fn runtime_and_udid() {
        assert_eq!(
            parse_runtime("com.apple.CoreSimulator.SimRuntime.iOS-18-2"),
            ("iOS".into(), vec![18, 2])
        );
        assert_eq!(
            parse_runtime("com.apple.CoreSimulator.SimRuntime.xrOS-2-0"),
            ("xrOS".into(), vec![2, 0])
        );
        assert!(is_udid("22222222-2222-2222-2222-222222222222"));
        assert!(is_udid("A1B2C3D4-0000-1111-2222-abcdefabcdef"));
        assert!(!is_udid("iPhone 15"));
        assert!(!is_udid("22222222-2222-2222-2222-22222222222"));
    }

    #[test]
    fn selection() {
        let devs = parse_device_list(LIST_JSON).unwrap();
        // By name: newest iOS runtime wins when nothing is booted.
        assert_eq!(
            select_device(&devs, Some("iPhone 15")).unwrap().udid,
            "22222222-2222-2222-2222-222222222222"
        );
        // By UDID (case-insensitive).
        assert_eq!(
            select_device(&devs, Some("11111111-1111-1111-1111-111111111111"))
                .unwrap()
                .runtime,
            "com.apple.CoreSimulator.SimRuntime.iOS-17-5"
        );
        assert!(matches!(
            select_device(&devs, Some("99999999-1111-1111-1111-111111111111")),
            Err(Error::NotFound(_))
        ));
        // Unavailable devices are not chosen by name.
        match select_device(&devs, Some("iPhone 16")) {
            Err(Error::NotFound(m)) => assert!(m.contains("iPhone 15"), "{m}"),
            other => panic!("{other:?}"),
        }
        // None and nothing booted: newest-runtime iPhone.
        assert_eq!(
            select_device(&devs, None).unwrap().udid,
            "22222222-2222-2222-2222-222222222222"
        );
        // Booted device preferred, both for None and for a name.
        let booted =
            parse_device_list(&with_booted("11111111-1111-1111-1111-111111111111")).unwrap();
        assert!(booted[0].is_booted());
        assert_eq!(
            select_device(&booted, None).unwrap().udid,
            "11111111-1111-1111-1111-111111111111"
        );
        assert_eq!(
            select_device(&booted, Some("iPhone 15")).unwrap().udid,
            "11111111-1111-1111-1111-111111111111"
        );
        assert!(select_device(&[], None).is_err());
    }

    /// `log show --style ndjson` shape (keys per macOS `log`), including the trailing
    /// `finished` record and an activity event.
    pub(crate) const LOG_NDJSON: &str = concat!(
        r#"{"traceID":1,"eventMessage":"App started","eventType":"logEvent","source":null,"formatString":"%{public}s","activityIdentifier":0,"subsystem":"com.example.app","category":"lifecycle","threadID":10,"senderImageUUID":"X","backtrace":{"frames":[]},"bootUUID":"","processImagePath":"\/Users\/me\/Library\/Developer\/CoreSimulator\/Devices\/U\/data\/Containers\/Bundle\/Application\/Z\/Example.app\/Example","timestamp":"2024-06-01 10:00:00.123456-0700","senderImagePath":"\/x","machTimestamp":1,"messageType":"Default","processImageUUID":"Y","processID":4242,"senderProgramCounter":1,"parentActivityIdentifier":0,"timezoneName":""}"#,
        "\n",
        r#"{"eventMessage":"activity","eventType":"activityCreateEvent","processImagePath":"\/usr\/libexec\/x","timestamp":"2024-06-01 10:00:00.200000-0700"}"#,
        "\n",
        "garbage line\n",
        "\n",
        r#"{"eventMessage":"boom \"quoted\"","eventType":"logEvent","processImagePath":"\/usr\/sbin\/backboardd","timestamp":"2024-06-01 10:00:01.000000-0700","messageType":"Error","processID":7}"#,
        "\n",
        r#"{"count":2,"finished":1}"#,
        "\n"
    );

    #[test]
    fn parses_ndjson_logs() {
        let lines = parse_log_ndjson(LOG_NDJSON, 100);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].process.as_deref(), Some("Example"));
        assert_eq!(lines[0].level.as_deref(), Some("Default"));
        assert_eq!(
            lines[0].timestamp.as_deref(),
            Some("2024-06-01 10:00:00.123456-0700")
        );
        assert_eq!(lines[0].message, "App started");
        assert_eq!(lines[1].process.as_deref(), Some("backboardd"));
        assert_eq!(lines[1].message, "boom \"quoted\"");
        let last = parse_log_ndjson(LOG_NDJSON, 1);
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].process.as_deref(), Some("backboardd"));
        assert!(parse_log_ndjson("", 10).is_empty());
        assert!(parse_log_ndjson(LOG_NDJSON, 0).is_empty());
    }

    #[test]
    fn log_argv() {
        assert_eq!(
            log_show_argv("U", 2.2, Some("My \"App\"")),
            vec![
                "xcrun",
                "simctl",
                "spawn",
                "U",
                "log",
                "show",
                "--last",
                "3",
                "--style",
                "ndjson",
                "--predicate",
                r#"process == "My \"App\"""#
            ]
        );
        assert_eq!(log_show_argv("U", 0.0, None)[7], "1");
        assert_eq!(log_show_argv("U", f64::NAN, Some(""))[7], "1");
        assert_eq!(log_show_argv("U", 0.0, Some("")).len(), 10);
        assert_eq!(process_predicate(r"a\b"), r#"process == "a\\b""#);
    }
}
