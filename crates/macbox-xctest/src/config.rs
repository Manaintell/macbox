//! The `XCTestConfiguration` keyed-archive schema.
//!
//! Field names, wire types and defaults come from an Xcode-written archive
//! and from three open-source encoders; docs/XCTEST.md cites each one.

use crate::archive::{self, Class, Field, Value};
use crate::Error;

/// Class chain Xcode writes for the configuration.
pub const CLASS_XCTEST_CONFIGURATION: &[&str] = &["XCTestConfiguration", "NSObject"];
/// Class chain of the `IDECapabilities` value.
pub const CLASS_XCT_CAPABILITIES: &[&str] = &["XCTCapabilities", "NSObject"];

/// `/Developer/...` automation framework path used for iOS < 17 by
/// go-ios and pymobiledevice3.
pub const AUTOMATION_FRAMEWORK_LEGACY: &str =
    "/Developer/Library/PrivateFrameworks/XCTAutomationSupport.framework";
/// `/System/Developer/...` automation framework path used for iOS >= 17 by
/// go-ios and pymobiledevice3.
pub const AUTOMATION_FRAMEWORK_IOS17: &str =
    "/System/Developer/Library/PrivateFrameworks/XCTAutomationSupport.framework";

/// The `IDECapabilities` dictionary go-ios and pymobiledevice3 send.
pub const DEFAULT_IDE_CAPABILITIES: &[&str] = &[
    "expected failure test capability",
    "test case run configurations",
    "test timeout capability",
    "test iterations",
    "request diagnostics for specific devices",
    "delayed attachment transfer",
    "skipped test capability",
    "daemon container sandbox extension",
    "ubiquitous test identifiers",
    "XCTIssue capability",
];

/// Keys written as `$null` by the go-ios/pymobiledevice3 defaults that have no
/// typed field here.
const DEFAULT_NULL_KEYS: &[&str] = &[
    "baselineFileRelativePath",
    "baselineFileURL",
    "testApplicationUserOverrides",
    "testBundleRelativePath",
];

/// A typed `XCTestConfiguration`.
///
/// `Option` object fields that are `None` are written as `$null` (UID 0), as
/// Foundation does for a nil `encodeObject:`. Keys this struct does not model
/// are kept, in order, in [`extra`](Self::extra) and written after the known
/// keys, so decoding and re-encoding loses nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct XcTestConfiguration {
    /// `testBundleURL`: absolute `file://` URL of the `.xctest` bundle on the
    /// device (NSURL with `NS.base` nil).
    pub test_bundle_url: String,
    /// `sessionIdentifier` (NSUUID).
    pub session_identifier: [u8; 16],
    /// `formatVersion` (NSNumber object; Xcode writes 2).
    pub format_version: Option<i64>,
    /// `productModuleName`.
    pub product_module_name: Option<String>,
    /// `targetApplicationBundleID`.
    pub target_application_bundle_id: Option<String>,
    /// `targetApplicationPath`.
    pub target_application_path: Option<String>,
    /// `targetApplicationArguments` (NSArray of NSString).
    pub target_application_arguments: Option<Vec<String>>,
    /// `targetApplicationEnvironment` (NSDictionary NSString -> NSString).
    pub target_application_environment: Option<Vec<(String, String)>>,
    /// `testApplicationDependencies` (NSDictionary bundle id -> path).
    pub test_application_dependencies: Option<Vec<(String, String)>>,
    /// `automationFrameworkPath`.
    pub automation_framework_path: Option<String>,
    /// `testsToRun` (NSSet of "Class/method" strings).
    pub tests_to_run: Option<Vec<String>>,
    /// `testsToSkip` (NSSet of "Class/method" strings).
    pub tests_to_skip: Option<Vec<String>>,
    /// `defaultTestExecutionTimeAllowance` (NSNumber object, seconds).
    pub default_test_execution_time_allowance: Option<i64>,
    /// `maximumTestExecutionTimeAllowance` (NSNumber object, seconds).
    pub maximum_test_execution_time_allowance: Option<i64>,
    /// `randomExecutionOrderingSeed` (NSNumber object).
    pub random_execution_ordering_seed: Option<i64>,
    /// `IDECapabilities`: an `XCTCapabilities` whose
    /// `capabilities-dictionary` maps capability names to NSNumbers.
    pub ide_capabilities: Option<Vec<(String, Value)>>,
    /// `aggregateStatisticsBeforeCrash` (opaque; normally
    /// `{XCSuiteRecordsKey: {}}`).
    pub aggregate_statistics_before_crash: Option<Value>,
    /// `initializeForUITesting` (inline bool).
    pub initialize_for_ui_testing: bool,
    /// `reportResultsToIDE` (inline bool).
    pub report_results_to_ide: bool,
    /// `reportActivities` (inline bool).
    pub report_activities: bool,
    /// `testsMustRunOnMainThread` (inline bool).
    pub tests_must_run_on_main_thread: bool,
    /// `testsDrivenByIDE` (inline bool).
    pub tests_driven_by_ide: bool,
    /// `testTimeoutsEnabled` (inline bool).
    pub test_timeouts_enabled: bool,
    /// `treatMissingBaselinesAsFailures` (inline bool).
    pub treat_missing_baselines_as_failures: bool,
    /// `disablePerformanceMetrics` (inline bool).
    pub disable_performance_metrics: bool,
    /// `emitOSLogs` (inline bool).
    pub emit_os_logs: bool,
    /// `gatherLocalizableStringsData` (inline bool).
    pub gather_localizable_strings_data: bool,
    /// `systemAttachmentLifetime` (inline integer; 0 keep always,
    /// 1 delete on success, 2 delete always).
    pub system_attachment_lifetime: i64,
    /// `userAttachmentLifetime` (inline integer, same values).
    pub user_attachment_lifetime: i64,
    /// `testExecutionOrdering` (inline integer).
    pub test_execution_ordering: i64,
    /// `preferredScreenCaptureFormat` (inline integer; omitted when `None`).
    pub preferred_screen_capture_format: Option<i64>,
    /// Other keys, kept in order.
    pub extra: Vec<(String, Field)>,
}

impl XcTestConfiguration {
    /// The defaults go-ios and pymobiledevice3 send to testmanagerd for an
    /// IDE-style (DTX-driven) run: `reportResultsToIDE = true`,
    /// `initializeForUITesting = true`, the full `IDECapabilities` set and
    /// the `/Developer` automation framework path. `formatVersion` is written
    /// as an NSNumber object (2), as Xcode writes it.
    pub fn new(test_bundle_url: impl Into<String>, session_identifier: [u8; 16]) -> Self {
        XcTestConfiguration {
            test_bundle_url: test_bundle_url.into(),
            session_identifier,
            format_version: Some(2),
            product_module_name: None,
            target_application_bundle_id: None,
            target_application_path: None,
            target_application_arguments: Some(Vec::new()),
            target_application_environment: None,
            test_application_dependencies: Some(Vec::new()),
            automation_framework_path: Some(AUTOMATION_FRAMEWORK_LEGACY.to_string()),
            tests_to_run: None,
            tests_to_skip: None,
            default_test_execution_time_allowance: None,
            maximum_test_execution_time_allowance: None,
            random_execution_ordering_seed: None,
            ide_capabilities: Some(
                DEFAULT_IDE_CAPABILITIES
                    .iter()
                    .map(|k| (k.to_string(), Value::Bool(true)))
                    .collect(),
            ),
            aggregate_statistics_before_crash: Some(default_aggregate_statistics()),
            initialize_for_ui_testing: true,
            report_results_to_ide: true,
            report_activities: true,
            tests_must_run_on_main_thread: true,
            tests_driven_by_ide: false,
            test_timeouts_enabled: false,
            treat_missing_baselines_as_failures: false,
            disable_performance_metrics: false,
            emit_os_logs: false,
            gather_localizable_strings_data: false,
            system_attachment_lifetime: 2,
            user_attachment_lifetime: 0,
            test_execution_ordering: 0,
            preferred_screen_capture_format: Some(2),
            extra: DEFAULT_NULL_KEYS
                .iter()
                .map(|k| (k.to_string(), Field::Ref(Value::Null)))
                .collect(),
        }
    }

    /// A configuration for launching WebDriverAgent on its own, with no IDE
    /// or DTX session on the other end (the vphone flow).
    ///
    /// Mirrors the overrides in vphone-ios-runner's
    /// `wda/make-xctestconfig.swift`: `testBundleURL =
    /// <app>/PlugIns/WebDriverAgentRunner.xctest`, `reportResultsToIDE =
    /// false`, `initializeForUITesting = true`, `testsMustRunOnMainThread =
    /// true`, `reportActivities = false`, `productModuleName =
    /// "WebDriverAgentRunner"`, `automationFrameworkPath =
    /// <app>/Frameworks/XCTAutomationSupport.framework`. The script leaves
    /// every other field at Xcode's class default; this uses the
    /// [`new`](Self::new) defaults for them. Use
    /// [`with_automation_framework_path`](Self::with_automation_framework_path)
    /// when the framework lives elsewhere.
    ///
    /// `app_path` is the installed `WebDriverAgentRunner-Runner.app` path in
    /// the guest; the result must be rebuilt whenever WDA is reinstalled.
    pub fn standalone_wda(app_path: &str, session_identifier: [u8; 16]) -> Self {
        let app = app_path.trim_end_matches('/');
        let mut c = XcTestConfiguration::new(
            file_url(&format!("{app}/PlugIns/WebDriverAgentRunner.xctest")),
            session_identifier,
        );
        c.report_results_to_ide = false;
        c.initialize_for_ui_testing = true;
        c.tests_must_run_on_main_thread = true;
        c.report_activities = false;
        c.product_module_name = Some("WebDriverAgentRunner".into());
        // Xcode writes an empty dictionary here (go-ios fixture); keep that shape.
        c.target_application_environment = Some(Vec::new());
        c.automation_framework_path =
            Some(format!("{app}/Frameworks/XCTAutomationSupport.framework"));
        c
    }

    pub fn with_automation_framework_path(mut self, path: impl Into<String>) -> Self {
        self.automation_framework_path = Some(path.into());
        self
    }

    /// The session identifier as an upper-case RFC 4122 string, the form the
    /// `XCTestSessionIdentifier` environment variable takes.
    pub fn session_identifier_string(&self) -> String {
        format_uuid(&self.session_identifier)
    }

    /// The keyed-archive object for this configuration.
    pub fn to_value(&self) -> Value {
        let mut f: Vec<(String, Field)> = Vec::new();
        let mut obj = |k: &str, v: Value| f.push((k.to_string(), Field::Ref(v)));
        let opt_str = |s: &Option<String>| s.clone().map(Value::String).unwrap_or(Value::Null);
        let opt_int = |i: &Option<i64>| i.map(Value::Integer).unwrap_or(Value::Null);
        let str_dict = |d: &Option<Vec<(String, String)>>| match d {
            Some(d) => Value::dict(d.iter().map(|(k, v)| (k.clone(), Value::String(v.clone())))),
            None => Value::Null,
        };
        let str_set = |s: &Option<Vec<String>>| match s {
            Some(s) => Value::set(s.iter().cloned().map(Value::String).collect()),
            None => Value::Null,
        };

        // Reference-typed fields first, in the order Xcode encodes them.
        if let Some(v) = self.format_version {
            obj("formatVersion", Value::Integer(v));
        }
        obj("testBundleURL", Value::url(self.test_bundle_url.clone()));
        obj(
            "targetApplicationArguments",
            match &self.target_application_arguments {
                Some(a) => Value::array(a.iter().cloned().map(Value::String).collect()),
                None => Value::Null,
            },
        );
        obj(
            "targetApplicationEnvironment",
            str_dict(&self.target_application_environment),
        );
        obj("sessionIdentifier", Value::Uuid(self.session_identifier));
        obj(
            "testApplicationDependencies",
            str_dict(&self.test_application_dependencies),
        );
        obj("productModuleName", opt_str(&self.product_module_name));
        obj(
            "aggregateStatisticsBeforeCrash",
            self.aggregate_statistics_before_crash
                .clone()
                .unwrap_or(Value::Null),
        );
        obj(
            "automationFrameworkPath",
            opt_str(&self.automation_framework_path),
        );
        obj(
            "defaultTestExecutionTimeAllowance",
            opt_int(&self.default_test_execution_time_allowance),
        );
        obj(
            "IDECapabilities",
            match &self.ide_capabilities {
                Some(caps) => Value::Object {
                    class: Class::new(CLASS_XCT_CAPABILITIES),
                    fields: vec![(
                        "capabilities-dictionary".into(),
                        Field::Ref(Value::dict(caps.iter().cloned())),
                    )],
                },
                None => Value::Null,
            },
        );
        obj(
            "targetApplicationBundleID",
            opt_str(&self.target_application_bundle_id),
        );
        obj(
            "targetApplicationPath",
            opt_str(&self.target_application_path),
        );
        obj("testsToRun", str_set(&self.tests_to_run));
        obj("testsToSkip", str_set(&self.tests_to_skip));
        obj(
            "maximumTestExecutionTimeAllowance",
            opt_int(&self.maximum_test_execution_time_allowance),
        );
        obj(
            "randomExecutionOrderingSeed",
            opt_int(&self.random_execution_ordering_seed),
        );

        // Inline scalars.
        for (k, b) in [
            ("initializeForUITesting", self.initialize_for_ui_testing),
            ("reportResultsToIDE", self.report_results_to_ide),
            ("reportActivities", self.report_activities),
            (
                "testsMustRunOnMainThread",
                self.tests_must_run_on_main_thread,
            ),
            ("testsDrivenByIDE", self.tests_driven_by_ide),
            ("testTimeoutsEnabled", self.test_timeouts_enabled),
            (
                "treatMissingBaselinesAsFailures",
                self.treat_missing_baselines_as_failures,
            ),
            (
                "disablePerformanceMetrics",
                self.disable_performance_metrics,
            ),
            ("emitOSLogs", self.emit_os_logs),
            (
                "gatherLocalizableStringsData",
                self.gather_localizable_strings_data,
            ),
        ] {
            f.push((k.into(), Field::Bool(b)));
        }
        for (k, i) in [
            ("systemAttachmentLifetime", self.system_attachment_lifetime),
            ("userAttachmentLifetime", self.user_attachment_lifetime),
            ("testExecutionOrdering", self.test_execution_ordering),
        ] {
            f.push((k.into(), Field::Integer(i)));
        }
        if let Some(i) = self.preferred_screen_capture_format {
            f.push(("preferredScreenCaptureFormat".into(), Field::Integer(i)));
        }
        f.extend(self.extra.iter().cloned());

        Value::Object {
            class: Class::new(CLASS_XCTEST_CONFIGURATION),
            fields: f,
        }
    }

    /// Rebuild a configuration from a decoded archive object.
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let fields = match value {
            Value::Object { class, fields } if class.name == "XCTestConfiguration" => fields,
            other => {
                return Err(Error::Schema(format!(
                    "root is {:?}, not XCTestConfiguration",
                    other.class_name()
                )))
            }
        };
        let mut c = XcTestConfiguration::new(String::new(), [0; 16]);
        // Start from "everything absent": keys missing from the archive decode
        // as nil / NO / 0, as -decodeObjectForKey: and friends return.
        c.extra.clear();
        c.preferred_screen_capture_format = None;
        c.format_version = None;
        c.target_application_arguments = None;
        c.test_application_dependencies = None;
        c.automation_framework_path = None;
        c.ide_capabilities = None;
        c.aggregate_statistics_before_crash = None;
        for b in [
            &mut c.initialize_for_ui_testing,
            &mut c.report_results_to_ide,
            &mut c.report_activities,
            &mut c.tests_must_run_on_main_thread,
        ] {
            *b = false;
        }
        c.system_attachment_lifetime = 0;
        let (mut have_url, mut have_session) = (false, false);

        for (key, field) in fields {
            let k = key.as_str();
            match k {
                "testBundleURL" => {
                    c.test_bundle_url = get_url(k, field)?;
                    have_url = true;
                }
                "sessionIdentifier" => match field {
                    Field::Ref(Value::Uuid(u)) => {
                        c.session_identifier = *u;
                        have_session = true;
                    }
                    other => return Err(mismatch(k, "NSUUID", other)),
                },
                "formatVersion" => c.format_version = get_opt_int(k, field)?,
                "productModuleName" => c.product_module_name = get_opt_str(k, field)?,
                "targetApplicationBundleID" => {
                    c.target_application_bundle_id = get_opt_str(k, field)?
                }
                "targetApplicationPath" => c.target_application_path = get_opt_str(k, field)?,
                "automationFrameworkPath" => c.automation_framework_path = get_opt_str(k, field)?,
                "targetApplicationArguments" => {
                    c.target_application_arguments = get_opt_str_list(k, field)?
                }
                "testsToRun" => c.tests_to_run = get_opt_str_list(k, field)?,
                "testsToSkip" => c.tests_to_skip = get_opt_str_list(k, field)?,
                "targetApplicationEnvironment" => {
                    c.target_application_environment = get_opt_str_dict(k, field)?
                }
                "testApplicationDependencies" => {
                    c.test_application_dependencies = get_opt_str_dict(k, field)?
                }
                "defaultTestExecutionTimeAllowance" => {
                    c.default_test_execution_time_allowance = get_opt_int(k, field)?
                }
                "maximumTestExecutionTimeAllowance" => {
                    c.maximum_test_execution_time_allowance = get_opt_int(k, field)?
                }
                "randomExecutionOrderingSeed" => {
                    c.random_execution_ordering_seed = get_opt_int(k, field)?
                }
                "IDECapabilities" => c.ide_capabilities = get_caps(k, field)?,
                "aggregateStatisticsBeforeCrash" => match field {
                    Field::Ref(Value::Null) => c.aggregate_statistics_before_crash = None,
                    Field::Ref(v) => c.aggregate_statistics_before_crash = Some(v.clone()),
                    other => return Err(mismatch(k, "object", other)),
                },
                "initializeForUITesting" => c.initialize_for_ui_testing = get_bool(k, field)?,
                "reportResultsToIDE" => c.report_results_to_ide = get_bool(k, field)?,
                "reportActivities" => c.report_activities = get_bool(k, field)?,
                "testsMustRunOnMainThread" => c.tests_must_run_on_main_thread = get_bool(k, field)?,
                "testsDrivenByIDE" => c.tests_driven_by_ide = get_bool(k, field)?,
                "testTimeoutsEnabled" => c.test_timeouts_enabled = get_bool(k, field)?,
                "treatMissingBaselinesAsFailures" => {
                    c.treat_missing_baselines_as_failures = get_bool(k, field)?
                }
                "disablePerformanceMetrics" => c.disable_performance_metrics = get_bool(k, field)?,
                "emitOSLogs" => c.emit_os_logs = get_bool(k, field)?,
                "gatherLocalizableStringsData" => {
                    c.gather_localizable_strings_data = get_bool(k, field)?
                }
                "systemAttachmentLifetime" => c.system_attachment_lifetime = get_int(k, field)?,
                "userAttachmentLifetime" => c.user_attachment_lifetime = get_int(k, field)?,
                "testExecutionOrdering" => c.test_execution_ordering = get_int(k, field)?,
                "preferredScreenCaptureFormat" => {
                    c.preferred_screen_capture_format = Some(get_int(k, field)?)
                }
                _ => c.extra.push((key.clone(), field.clone())),
            }
        }
        if !have_url {
            return Err(Error::Schema("missing testBundleURL".into()));
        }
        if !have_session {
            return Err(Error::Schema("missing sessionIdentifier".into()));
        }
        Ok(c)
    }
}

/// `{XCSuiteRecordsKey: {}}` with the NSMutableDictionary class Xcode uses.
pub fn default_aggregate_statistics() -> Value {
    Value::mutable_dict([(
        "XCSuiteRecordsKey",
        Value::mutable_dict(Vec::<(String, Value)>::new()),
    )])
}

/// Encode a configuration as a binary `NSKeyedArchiver` archive, ready to be
/// written to the path given in `XCTestConfigurationFilePath`.
pub fn encode(config: &XcTestConfiguration) -> Vec<u8> {
    archive::archive(&config.to_value())
}

/// Decode an `.xctestconfiguration` archive.
pub fn decode(bytes: &[u8]) -> Result<XcTestConfiguration, Error> {
    XcTestConfiguration::from_value(&archive::unarchive(bytes)?)
}

// ---------------------------------------------------------------------------
// Field helpers
// ---------------------------------------------------------------------------

fn mismatch(key: &str, want: &str, got: &Field) -> Error {
    Error::Schema(format!("{key}: expected {want}, got {got:?}"))
}

fn get_bool(k: &str, f: &Field) -> Result<bool, Error> {
    match f {
        Field::Bool(b) => Ok(*b),
        Field::Integer(i) => Ok(*i != 0),
        other => Err(mismatch(k, "inline bool", other)),
    }
}

fn get_int(k: &str, f: &Field) -> Result<i64, Error> {
    match f {
        Field::Integer(i) => Ok(*i),
        Field::Ref(Value::Integer(i)) => Ok(*i),
        other => Err(mismatch(k, "inline integer", other)),
    }
}

fn get_opt_int(k: &str, f: &Field) -> Result<Option<i64>, Error> {
    match f {
        Field::Ref(Value::Null) => Ok(None),
        Field::Ref(Value::Integer(i)) | Field::Integer(i) => Ok(Some(*i)),
        // pymobiledevice3 / appium-ios-remotexpc store formatVersion as a bare UID entry.
        Field::Ref(Value::Uid(u)) => Ok(Some(*u as i64)),
        Field::Ref(Value::Real(r)) | Field::Real(r) if r.fract() == 0.0 => Ok(Some(*r as i64)),
        other => Err(mismatch(k, "NSNumber or nil", other)),
    }
}

fn get_opt_str(k: &str, f: &Field) -> Result<Option<String>, Error> {
    match f {
        Field::Ref(Value::Null) => Ok(None),
        Field::Ref(Value::String(s)) => Ok(Some(s.clone())),
        other => Err(mismatch(k, "NSString or nil", other)),
    }
}

fn strings(k: &str, items: &[Value]) -> Result<Vec<String>, Error> {
    items
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .ok_or_else(|| Error::Schema(format!("{k}: non-string member {v:?}")))
        })
        .collect()
}

fn get_opt_str_list(k: &str, f: &Field) -> Result<Option<Vec<String>>, Error> {
    match f {
        Field::Ref(Value::Null) => Ok(None),
        Field::Ref(Value::Array { items, .. }) | Field::Ref(Value::Set { items, .. }) => {
            Ok(Some(strings(k, items)?))
        }
        other => Err(mismatch(k, "NSArray/NSSet of NSString or nil", other)),
    }
}

fn get_opt_str_dict(k: &str, f: &Field) -> Result<Option<Vec<(String, String)>>, Error> {
    match f {
        Field::Ref(Value::Null) => Ok(None),
        Field::Ref(Value::Dict { entries, .. }) => entries
            .iter()
            .map(|(a, b)| match (a, b) {
                (Value::String(a), Value::String(b)) => Ok((a.clone(), b.clone())),
                _ => Err(Error::Schema(format!(
                    "{k}: non-string entry {a:?} => {b:?}"
                ))),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        other => Err(mismatch(k, "NSDictionary of NSString or nil", other)),
    }
}

fn get_url(k: &str, f: &Field) -> Result<String, Error> {
    match f {
        Field::Ref(Value::Url { base, relative }) => match (&**base, &**relative) {
            (Value::Null, Value::String(s)) => Ok(s.clone()),
            _ => Err(Error::Schema(format!(
                "{k}: only absolute NSURLs (NS.base nil) are supported, got base {base:?}"
            ))),
        },
        other => Err(mismatch(k, "NSURL", other)),
    }
}

fn get_caps(k: &str, f: &Field) -> Result<Option<Vec<(String, Value)>>, Error> {
    let fields = match f {
        Field::Ref(Value::Null) => return Ok(None),
        Field::Ref(Value::Object { class, fields }) if class.name == "XCTCapabilities" => fields,
        other => return Err(mismatch(k, "XCTCapabilities", other)),
    };
    match fields.iter().find(|(n, _)| n == "capabilities-dictionary") {
        Some((_, Field::Ref(Value::Dict { entries, .. }))) => entries
            .iter()
            .map(|(a, b)| match a {
                Value::String(a) => Ok((a.clone(), b.clone())),
                _ => Err(Error::Schema(format!("{k}: non-string capability {a:?}"))),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        _ => Err(Error::Schema(format!(
            "{k}: XCTCapabilities without capabilities-dictionary"
        ))),
    }
}

// ---------------------------------------------------------------------------
// UUID and URL helpers
// ---------------------------------------------------------------------------

/// Upper-case RFC 4122 form, e.g. `BE7EDFCE-DA6A-402D-95D3-2D919955A29A`.
pub fn format_uuid(b: &[u8; 16]) -> String {
    let h: String = b.iter().map(|x| format!("{x:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// Parse a UUID with or without dashes, either case.
pub fn parse_uuid(s: &str) -> Result<[u8; 16], Error> {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Error::Schema(format!("invalid UUID {s:?}")));
    }
    let mut out = [0u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).expect("validated hex");
    }
    Ok(out)
}

/// A random (version 4) UUID from the operating system's random source.
pub fn random_session_id() -> std::io::Result<[u8; 16]> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    Ok(b)
}

/// `file://` URL for an absolute path, percent-encoding bytes outside the
/// characters `NSURL` leaves unescaped in a path (RFC 3986 unreserved,
/// sub-delims, `:`, `@`, `/`).
pub fn file_url(path: &str) -> String {
    let mut out = String::from("file://");
    for &b in path.as_bytes() {
        let keep = b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/".contains(&b);
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_helpers() {
        let u = parse_uuid("be7edfce-da6a-402d-95d3-2d919955a29a").unwrap();
        assert_eq!(format_uuid(&u), "BE7EDFCE-DA6A-402D-95D3-2D919955A29A");
        assert!(parse_uuid("nope").is_err());
        let r = random_session_id().unwrap();
        assert_eq!(r[6] >> 4, 4);
        assert_eq!(r[8] >> 6, 2);
    }

    #[test]
    fn file_url_escapes() {
        assert_eq!(file_url("/a b/c%d"), "file:///a%20b/c%25d");
        assert_eq!(file_url("/x/Y-1_2.app"), "file:///x/Y-1_2.app");
    }

    #[test]
    fn standalone_preset_fields() {
        let c = XcTestConfiguration::standalone_wda(
            "/private/var/containers/Bundle/Application/X/W.app/",
            [1; 16],
        );
        assert_eq!(
            c.test_bundle_url,
            "file:///private/var/containers/Bundle/Application/X/W.app/PlugIns/WebDriverAgentRunner.xctest"
        );
        assert!(!c.report_results_to_ide);
        assert!(!c.report_activities);
        assert!(c.initialize_for_ui_testing);
        assert_eq!(
            c.automation_framework_path.as_deref(),
            Some("/private/var/containers/Bundle/Application/X/W.app/Frameworks/XCTAutomationSupport.framework")
        );
    }

    #[test]
    fn round_trip() {
        let mut c = XcTestConfiguration::new("file:///t.xctest", [3; 16]);
        c.tests_to_run = Some(vec!["A/b".into(), "C".into()]);
        c.target_application_environment = Some(vec![("K".into(), "V".into())]);
        c.target_application_bundle_id = Some("com.example".into());
        c.default_test_execution_time_allowance = Some(600);
        c.extra.push(("unknownFlag".into(), Field::Bool(true)));
        assert_eq!(decode(&encode(&c)).unwrap(), c);
    }

    #[test]
    fn rejects_wrong_root_and_missing_fields() {
        let v = archive::archive(&Value::string("x"));
        assert!(decode(&v).is_err());
        let v = archive::archive(&Value::Object {
            class: Class::new(CLASS_XCTEST_CONFIGURATION),
            fields: vec![],
        });
        assert!(decode(&v)
            .unwrap_err()
            .to_string()
            .contains("testBundleURL"));
    }
}
