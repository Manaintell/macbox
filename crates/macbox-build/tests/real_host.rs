//! Real-toolchain smoke tests. Ignored by default because they need swift / cargo / xtool on
//! the host; run with `cargo test -p macbox-build -- --ignored --nocapture`.

use macbox_build::{build, detect, doctor, BuildRequest, ProjectKind};
use macbox_core::{MacboxConfig, Platform};

#[tokio::test]
#[ignore = "runs the real host toolchain"]
async fn doctor_on_host() {
    for c in doctor(&MacboxConfig::default()).await {
        println!("{:<36} ok={:<5} {} {}", c.name, c.ok, c.detail, c.hint);
    }
}

#[tokio::test]
#[ignore = "needs swift on PATH (and the darwin SDK on Linux)"]
async fn swiftpm_executable_to_app() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("Package.swift"),
        "// swift-tools-version: 5.9\nimport PackageDescription\nlet package = Package(name: \"Hello\", targets: [.executableTarget(name: \"Hello\", path: \"Sources\")])\n",
    )
    .unwrap();
    std::fs::create_dir(d.path().join("Sources")).unwrap();
    std::fs::write(d.path().join("Sources/main.swift"), "print(\"hi\")\n").unwrap();
    assert_eq!(detect(d.path()).unwrap(), ProjectKind::SwiftPmMacos);
    let req = BuildRequest {
        project_dir: d.path().into(),
        ..Default::default()
    };
    let a = build(&MacboxConfig::default(), &req).await.unwrap();
    println!("{a:?}");
    assert_eq!(a.platform, Platform::Macos);
    assert!(a.path.join("Contents/MacOS/Hello").is_file());
    assert!(a.path.join("Contents/Info.plist").is_file());
}

#[tokio::test]
#[ignore = "needs cargo + aarch64-apple-darwin (osxcross on Linux)"]
async fn cargo_binary_to_app() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("Cargo.toml"),
        "[package]\nname = \"hello-rs\"\nversion = \"0.2.0\"\nedition = \"2021\"\n[workspace]\n",
    )
    .unwrap();
    std::fs::create_dir(d.path().join("src")).unwrap();
    std::fs::write(
        d.path().join("src/main.rs"),
        "fn main() { println!(\"hi\"); }\n",
    )
    .unwrap();
    let req = BuildRequest {
        project_dir: d.path().into(),
        ..Default::default()
    };
    let a = build(&MacboxConfig::default(), &req).await.unwrap();
    println!("{a:?}");
    assert_eq!(a.bundle_id.as_deref(), Some("com.example.hello-rs"));
    assert!(a.path.join("Contents/MacOS/hello-rs").is_file());
}

/// Point `MACBOX_TEST_XTOOL_DIR` at a directory containing a real `xtool` binary.
#[tokio::test]
#[ignore = "needs a real xtool binary"]
async fn doctor_with_real_xtool() {
    let Some(dir) = std::env::var_os("MACBOX_TEST_XTOOL_DIR") else {
        eprintln!("MACBOX_TEST_XTOOL_DIR unset; skipping");
        return;
    };
    let checks = macbox_build::doctor_in(&MacboxConfig::default(), Some(dir)).await;
    for c in &checks {
        println!("{:<36} ok={:<5} {} {}", c.name, c.ok, c.detail, c.hint);
    }
    let x = checks.iter().find(|c| c.name == "xtool").unwrap();
    assert!(x.ok);
    let sdk = checks
        .iter()
        .find(|c| c.name == "xtool darwin SDK")
        .unwrap();
    assert!(
        sdk.detail.contains("not installed") || sdk.detail.contains("installed:"),
        "{sdk:?}"
    );
}
