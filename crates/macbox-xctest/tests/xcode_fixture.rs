//! Checks against an archive written by Xcode's own `XCTestConfiguration`
//! (`NSKeyedArchiver`), taken from go-ios's test fixtures
//! (danielpaulus/go-ios@ce32dae, ios/nskeyedarchiver/fixtures/xctestconfiguration.bin,
//! MIT). The only change is one same-length byte substitution that replaces a
//! developer's home directory name with `example-user`.

use macbox_xctest::bplist::{self, Plist};
use macbox_xctest::{decode, encode, format_uuid, Field, Value};

const XCODE: &[u8] = include_bytes!("fixtures/xcode-wda-go-ios.xctestconfiguration");

fn objects(p: &Plist) -> &[Plist] {
    p.get("$objects").unwrap().as_array().unwrap()
}

/// Normalize a plist so dictionary key order does not matter.
fn sorted(p: &Plist) -> Plist {
    match p {
        Plist::Dict(d) => {
            let mut d: Vec<_> = d.iter().map(|(k, v)| (k.clone(), sorted(v))).collect();
            d.sort_by(|a, b| a.0.cmp(&b.0));
            Plist::Dict(d)
        }
        Plist::Array(a) => Plist::Array(a.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

#[test]
fn decodes_xcode_written_archive() {
    let c = decode(XCODE).unwrap();
    assert_eq!(
        c.test_bundle_url,
        "file:///private/var/containers/Bundle/Application/D88B04C9-BC72-47D5-9CD0-0E2CBD299DCE/WebDriverAgentRunner-Runner.app/PlugIns/WebDriverAgentRunner.xctest"
    );
    assert_eq!(
        format_uuid(&c.session_identifier),
        "BE7EDFCE-DA6A-402D-95D3-2D919955A29A"
    );
    assert_eq!(c.format_version, Some(2));
    assert_eq!(
        c.product_module_name.as_deref(),
        Some("WebDriverAgentRunner")
    );
    assert_eq!(c.default_test_execution_time_allowance, Some(600));
    assert!(c.report_results_to_ide && c.report_activities && c.initialize_for_ui_testing);
    assert!(c.tests_must_run_on_main_thread);
    assert_eq!(c.system_attachment_lifetime, 2);
    assert_eq!(c.user_attachment_lifetime, 1);
    assert_eq!(c.preferred_screen_capture_format, None);
    assert_eq!(c.target_application_arguments, Some(vec![]));
    assert_eq!(c.target_application_environment, Some(vec![]));
    assert_eq!(
        c.automation_framework_path.as_deref(),
        Some("/Developer/Library/PrivateFrameworks/XCTAutomationSupport.framework")
    );
    // Xcode writes the capability values as the integer 1, not a boolean.
    let caps = c.ide_capabilities.as_ref().unwrap();
    assert_eq!(caps.len(), 3);
    assert!(caps.iter().all(|(_, v)| *v == Value::Integer(1)));
    // Keys this crate does not model are preserved.
    let extra: Vec<&str> = c.extra.iter().map(|(k, _)| k.as_str()).collect();
    for k in [
        "baselineFileRelativePath",
        "baselineFileURL",
        "performanceTestConfiguration",
        "testApplicationUserOverrides",
        "testBundleRelativePath",
        "traceCollectionEnabled_v2",
    ] {
        assert!(extra.contains(&k), "{k} missing from {extra:?}");
    }
    assert!(c.extra.iter().all(|(_, f)| *f == Field::Ref(Value::Null)));
}

#[test]
fn reencoding_round_trips() {
    let c = decode(XCODE).unwrap();
    assert_eq!(decode(&encode(&c)).unwrap(), c);
}

/// Every key of the root object has the same wire kind (inline bool/int,
/// nil, or reference to the same class / scalar type) as Xcode wrote.
#[test]
fn reencoding_matches_xcode_wire_types() {
    let ours = bplist::from_bytes(&encode(&decode(XCODE).unwrap())).unwrap();
    let theirs = bplist::from_bytes(XCODE).unwrap();
    fn kinds(p: &Plist) -> Vec<(String, String)> {
        let objs = objects(p);
        let root = &objs[1];
        let mut out: Vec<(String, String)> = root
            .as_dict()
            .unwrap()
            .iter()
            .filter(|(k, _)| k != "$class")
            .map(|(k, v)| {
                let kind = match v {
                    Plist::Bool(_) => "inline bool".to_string(),
                    Plist::Integer(_) => "inline int".to_string(),
                    Plist::Uid(0) => "nil".to_string(),
                    Plist::Uid(n) => match &objs[*n as usize] {
                        Plist::Dict(_) => {
                            let cls = objs[*n as usize].get("$class").unwrap();
                            let Plist::Uid(c) = cls else { panic!() };
                            format!("ref {:?}", objs[*c as usize].get("$classes").unwrap())
                        }
                        Plist::Integer(_) => "ref NSNumber(int)".into(),
                        Plist::String(_) => "ref NSString".into(),
                        other => format!("ref {other:?}"),
                    },
                    other => format!("{other:?}"),
                };
                (k.clone(), kind)
            })
            .collect();
        out.sort();
        out
    }
    assert_eq!(kinds(&ours), kinds(&theirs));
}

/// Stronger: the whole `$objects` table (order, sharing, class records) is
/// identical to Xcode's once dictionary key order is ignored. Only the key
/// order inside dictionaries differs, which is CoreFoundation hash order.
#[test]
fn reencoding_reproduces_xcode_object_table() {
    let ours = bplist::from_bytes(&encode(&decode(XCODE).unwrap())).unwrap();
    let theirs = bplist::from_bytes(XCODE).unwrap();
    assert_eq!(sorted(&ours), sorted(&theirs));
}
