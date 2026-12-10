//! Byte-level golden tests for the two presets.
//!
//! Regenerate with `MACBOX_XCTEST_BLESS=1 cargo test -p macbox-xctest --test golden`
//! and re-run the external checks in `tests/external.rs` on the new files.

use std::path::PathBuf;

use macbox_xctest::bplist::{self, Plist};
use macbox_xctest::{decode, encode, parse_uuid, XcTestConfiguration};

pub const APP: &str =
    "/private/var/containers/Bundle/Application/00000000-0000-4000-8000-000000000001/WebDriverAgentRunner-Runner.app";
pub const SESSION: &str = "6B1E0C5A-2F4D-4E8B-9C3A-7D5F1E2A4B6C";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn check_golden(name: &str, bytes: &[u8]) {
    let path = fixture(name);
    if std::env::var_os("MACBOX_XCTEST_BLESS").is_some() {
        std::fs::write(&path, bytes).unwrap();
    }
    let want = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(
        want == bytes,
        "{name} changed ({} bytes, golden {} bytes); re-bless and re-verify",
        bytes.len(),
        want.len()
    );
}

fn standalone() -> XcTestConfiguration {
    XcTestConfiguration::standalone_wda(APP, parse_uuid(SESSION).unwrap())
}

fn ide_default() -> XcTestConfiguration {
    XcTestConfiguration::new(
        format!("file://{APP}/PlugIns/WebDriverAgentRunner.xctest"),
        parse_uuid(SESSION).unwrap(),
    )
}

#[test]
fn standalone_wda_golden() {
    let bytes = encode(&standalone());
    check_golden("standalone-wda.xctestconfiguration", &bytes);
    assert_eq!(decode(&bytes).unwrap(), standalone());
}

#[test]
fn ide_default_golden() {
    let bytes = encode(&ide_default());
    check_golden("ide-default.xctestconfiguration", &bytes);
    assert_eq!(decode(&bytes).unwrap(), ide_default());
}

#[test]
fn encoding_is_deterministic() {
    assert_eq!(encode(&standalone()), encode(&standalone()));
}

#[test]
fn standalone_wire_layout() {
    let p = bplist::from_bytes(&encode(&standalone())).unwrap();
    assert_eq!(
        p.get("$archiver"),
        Some(&Plist::String("NSKeyedArchiver".into()))
    );
    assert_eq!(p.get("$version"), Some(&Plist::Integer(100_000)));
    assert_eq!(p.get("$top").unwrap().get("root"), Some(&Plist::Uid(1)));
    let objs = p.get("$objects").unwrap().as_array().unwrap();
    assert_eq!(objs[0], Plist::String("$null".into()));
    let root = &objs[1];
    let deref = |k: &str| match root.get(k).unwrap() {
        Plist::Uid(n) => &objs[*n as usize],
        other => panic!("{k} is inline {other:?}"),
    };
    // formatVersion is a referenced NSNumber, as Xcode writes it.
    assert_eq!(deref("formatVersion"), &Plist::Integer(2));
    assert_eq!(root.get("reportResultsToIDE"), Some(&Plist::Bool(false)));
    assert_eq!(root.get("reportActivities"), Some(&Plist::Bool(false)));
    assert_eq!(root.get("initializeForUITesting"), Some(&Plist::Bool(true)));
    assert_eq!(
        root.get("testsMustRunOnMainThread"),
        Some(&Plist::Bool(true))
    );
    assert_eq!(
        root.get("systemAttachmentLifetime"),
        Some(&Plist::Integer(2))
    );
    assert_eq!(root.get("targetApplicationBundleID"), Some(&Plist::Uid(0)));
    let url = deref("testBundleURL");
    assert_eq!(url.get("NS.base"), Some(&Plist::Uid(0)));
    let Some(Plist::Uid(rel)) = url.get("NS.relative") else {
        panic!()
    };
    assert_eq!(
        objs[*rel as usize],
        Plist::String(format!("file://{APP}/PlugIns/WebDriverAgentRunner.xctest"))
    );
    let uuid = deref("sessionIdentifier");
    assert_eq!(
        uuid.get("NS.uuidbytes"),
        Some(&Plist::Data(parse_uuid(SESSION).unwrap().to_vec()))
    );
    let Some(Plist::Uid(cls)) = root.get("$class") else {
        panic!()
    };
    assert_eq!(
        objs[*cls as usize].get("$classes"),
        Some(&Plist::Array(vec![
            Plist::String("XCTestConfiguration".into()),
            Plist::String("NSObject".into())
        ]))
    );
}

#[test]
fn tests_to_run_is_an_nsset() {
    let mut c = standalone();
    c.tests_to_run = Some(vec!["UITestingUITests/testRunner".into()]);
    let p = bplist::from_bytes(&encode(&c)).unwrap();
    let objs = p.get("$objects").unwrap().as_array().unwrap();
    let Some(Plist::Uid(n)) = objs[1].get("testsToRun") else {
        panic!()
    };
    let Some(Plist::Uid(cls)) = objs[*n as usize].get("$class") else {
        panic!()
    };
    assert_eq!(
        objs[*cls as usize].get("$classname"),
        Some(&Plist::String("NSSet".into()))
    );
    assert_eq!(decode(&encode(&c)).unwrap(), c);
}

/// pymobiledevice3 and appium-ios-remotexpc store `formatVersion` as a bare
/// `CF$UID` entry in `$objects`; the decoder accepts it.
#[test]
fn accepts_third_party_format_version_quirk() {
    use macbox_xctest::archive::{archive_plist, unarchive_top};
    let mut p = archive_plist(&standalone().to_value());
    let Plist::Dict(top) = &mut p else { panic!() };
    let objs = match &mut top.iter_mut().find(|(k, _)| k == "$objects").unwrap().1 {
        Plist::Array(a) => a,
        _ => panic!(),
    };
    let Plist::Dict(root) = &objs[1] else {
        panic!()
    };
    let Some((_, Plist::Uid(n))) = root.iter().find(|(k, _)| k == "formatVersion") else {
        panic!()
    };
    let n = *n as usize;
    objs[n] = Plist::Uid(2);
    let v = unarchive_top(&p).unwrap().remove(0).1;
    let c = XcTestConfiguration::from_value(&v).unwrap();
    assert_eq!(c.format_version, Some(2));
    let bytes = bplist::to_bytes(&p);
    assert_eq!(decode(&bytes).unwrap().format_version, Some(2));
}

#[test]
fn unicode_and_escaped_paths() {
    let c = XcTestConfiguration::standalone_wda("/var/tmp/Caf\u{e9} App.app", [9; 16]);
    assert_eq!(
        c.test_bundle_url,
        "file:///var/tmp/Caf%C3%A9%20App.app/PlugIns/WebDriverAgentRunner.xctest"
    );
    assert_eq!(
        c.automation_framework_path.as_deref(),
        Some("/var/tmp/Caf\u{e9} App.app/Frameworks/XCTAutomationSupport.framework")
    );
    assert_eq!(decode(&encode(&c)).unwrap(), c);
}
