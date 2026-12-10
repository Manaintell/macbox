//! Cross-checks of the committed fixtures with independent decoders.
//!
//! All are `#[ignore]`d because they need host tools; each one skips (passes
//! with a note) when its tool is missing. Run them with
//!
//! ```text
//! cargo test -p macbox-xctest --test external -- --ignored --nocapture
//! ```
//!
//! - `plutil` (macOS): lint + XML conversion.
//! - `swift` (macOS): Foundation's `NSKeyedUnarchiver` with stand-in classes
//!   (tests/swift/decode_xctestconfig.swift).
//! - `python3`: stdlib `plistlib`, which understands `CF$UID`.
//! - `npx rea-agents`: `inspect-keyed-archive` and `inspect-plist`.
//!
//! The rea and swift checks may need to run outside a sandbox (npm network
//! access, clang module cache).

use std::path::{Path, PathBuf};
use std::process::Command;

const FIXTURES: &[&str] = &[
    "standalone-wda.xctestconfiguration",
    "ide-default.xctestconfiguration",
    "xcode-wda-go-ios.xctestconfiguration",
];

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn fixture(name: &str) -> PathBuf {
    dir().join("fixtures").join(name)
}

fn have(tool: &str) -> bool {
    let ok = Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {tool}"))
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        eprintln!("skipping: {tool} not found");
    }
    ok
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().expect("spawn");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{cmd:?} failed: {}\n{stdout}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

fn scratch() -> PathBuf {
    let d = std::env::temp_dir().join(format!("macbox-xctest-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
#[ignore]
fn plutil_accepts_fixtures() {
    if !have("plutil") {
        return;
    }
    for f in FIXTURES {
        let path = fixture(f);
        run(Command::new("plutil").arg("-lint").arg(&path));
        let xml = run(Command::new("plutil")
            .args(["-convert", "xml1", "-o", "-"])
            .arg(&path));
        for needle in [
            "<string>NSKeyedArchiver</string>",
            "<integer>100000</integer>",
            "<string>XCTestConfiguration</string>",
            "<key>NS.uuidbytes</key>",
            "<key>NS.relative</key>",
            "<key>CF$UID</key>",
        ] {
            assert!(xml.contains(needle), "{f}: missing {needle}");
        }
    }
}

#[test]
#[ignore]
fn foundation_unarchiver_decodes_fixtures() {
    if !have("swift") {
        return;
    }
    let script = dir().join("swift/decode_xctestconfig.swift");
    let cache = scratch().join("clang-module-cache");
    for f in FIXTURES {
        let out = run(Command::new("swift")
            .arg("-module-cache-path")
            .arg(&cache)
            .env("CLANG_MODULE_CACHE_PATH", &cache)
            .arg(&script)
            .arg(fixture(f)));
        assert!(out.contains("root = Config"), "{f}: {out}");
        assert!(out.contains("formatVersion = NSNumber(2)"), "{f}: {out}");
        assert!(out.contains("testBundleURL = NSURL(file:///"), "{f}: {out}");
        assert!(out.contains("isFileURL=true"), "{f}: {out}");
        assert!(out.contains("sessionIdentifier = NSUUID("), "{f}: {out}");
        assert!(
            out.contains("IDECapabilities = XCTCapabilities("),
            "{f}: {out}"
        );
        assert!(
            out.contains("aggregateStatisticsBeforeCrash = __NSDictionaryM(count=1)"),
            "{f}: {out}"
        );
        assert!(
            out.contains("initializeForUITesting = bool(true)"),
            "{f}: {out}"
        );
    }
    let out = run(Command::new("swift")
        .arg("-module-cache-path")
        .arg(&cache)
        .env("CLANG_MODULE_CACHE_PATH", &cache)
        .arg(&script)
        .arg(fixture("standalone-wda.xctestconfiguration")));
    for line in [
        "reportResultsToIDE = bool(false)",
        "reportActivities = bool(false)",
        "testsMustRunOnMainThread = bool(true)",
        "sessionIdentifier = NSUUID(6B1E0C5A-2F4D-4E8B-9C3A-7D5F1E2A4B6C)",
        "productModuleName = NSString(WebDriverAgentRunner)",
        "targetApplicationBundleID = nil",
    ] {
        assert!(out.contains(line), "missing {line:?} in\n{out}");
    }
}

#[test]
#[ignore]
fn python_plistlib_reads_uids() {
    if !have("python3") {
        return;
    }
    let code = r#"
import plistlib, sys
for f in sys.argv[1:]:
    d = plistlib.load(open(f, "rb"))
    o = d["$objects"]
    assert d["$archiver"] == "NSKeyedArchiver" and d["$version"] == 100000, f
    assert o[0] == "$null", f
    root = o[d["$top"]["root"].data]
    assert o[root["$class"].data]["$classname"] == "XCTestConfiguration", f
    url = o[root["testBundleURL"].data]
    assert url["NS.base"].data == 0 and o[url["NS.relative"].data].startswith("file:///"), f
    assert len(o[root["sessionIdentifier"].data]["NS.uuidbytes"]) == 16, f
    assert o[root["formatVersion"].data] == 2, f
    print("ok", f.rsplit("/", 1)[-1])
"#;
    let mut cmd = Command::new("python3");
    cmd.args(["-I", "-c", code]);
    for f in FIXTURES {
        cmd.arg(fixture(f));
    }
    let out = run(&mut cmd);
    assert_eq!(out.matches("ok ").count(), FIXTURES.len(), "{out}");
}

fn rea(args: &[&str], file: &Path) -> String {
    run(Command::new("npx")
        .args(["-y", "rea-agents"])
        .args(args)
        .arg(file)
        .args(["--format", "json"]))
}

#[test]
#[ignore]
fn rea_inspects_fixtures() {
    if !have("npx") {
        return;
    }
    for f in FIXTURES {
        let path = fixture(f);
        let ka = rea(&["inspect-keyed-archive"], &path);
        assert!(
            ka.contains(r#""archive_format":"binary-plist""#),
            "{f}: {ka}"
        );
        assert!(ka.contains(r#""roots":{"root":{"UID":1}}"#), "{f}: {ka}");
        assert!(ka.contains(r#""class_name":"XCTestConfiguration""#), "{f}");
        assert!(ka.contains(r#""class_name":"NSUUID""#), "{f}");
        assert!(ka.contains(r#""class_name":"NSURL""#), "{f}");
        assert!(ka.contains(r#""class_name":"XCTCapabilities""#), "{f}");
        assert!(ka.contains(r#""truncated":false"#), "{f}");
        assert!(!ka.contains(r#""status":"error""#), "{f}");

        let pl = rea(&["inspect-plist"], &path);
        assert!(pl.contains(r#""format":"binary""#), "{f}: {pl}");
        assert!(pl.contains(r#""$archiver":"NSKeyedArchiver""#), "{f}");
    }
}
