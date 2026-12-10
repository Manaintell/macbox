//! build_with() against a fake package manager on a private PATH.

mod common;

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use macbox_core::{Error, Platform};
use macbox_electron::{
    build_with, ElectronBuildOptions, ElectronBuildRequest, ElectronTarget, HostOs, MacArch,
};

/// A fake `npx` that records argv/env and creates electron-builder-shaped output.
fn fake_npx(bin: &Path, record: &Path) {
    common::write_exec(
        &bin.join("npx"),
        &format!(
            r#"#!/bin/sh
echo "$*" > '{rec}'
echo "CSC_IDENTITY_AUTO_DISCOVERY=$CSC_IDENTITY_AUTO_DISCOVERY CSC_LINK=$CSC_LINK" >> '{rec}'
out=""
for a in "$@"; do case "$a" in -c.directories.output=*) out="${{a#-c.directories.output=}}";; esac; done
case "$*" in
  *--fail*) echo "  ⨯ build failed" >&2; exit 1;;
  *"--mac zip --arm64"*)
    mkdir -p "$out/mac-arm64/Demo.app/Contents"
    printf '<plist><dict><key>CFBundleIdentifier</key><string>com.example.demo</string></dict></plist>' > "$out/mac-arm64/Demo.app/Contents/Info.plist"
    echo zip > "$out/Demo-1.0.0-arm64-mac.zip";;
  *"--linux dir"*) mkdir -p "$out/linux-unpacked" "$out/linux-arm64-unpacked";;
esac
echo "  • electron-builder  version=26.0.0"
"#,
            rec = record.display()
        ),
    );
}

fn project(dir: &Path) {
    std::fs::write(
        dir.join("package.json"),
        r#"{"name":"Demo","version":"1.0.0","devDependencies":{"electron":"38.0.0","electron-builder":"26.0.0"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("node_modules/.bin")).unwrap();
    std::fs::write(dir.join("node_modules/.bin/electron-builder"), "").unwrap();
}

fn opts(bin: &Path) -> ElectronBuildOptions {
    let mut path = OsString::from(bin.as_os_str());
    path.push(":/usr/bin:/bin");
    ElectronBuildOptions {
        search_path: Some(path),
        timeout: Duration::from_secs(30),
        host_os: HostOs::Linux,
        ..Default::default()
    }
}

#[tokio::test]
async fn mac_zip_build_finds_app_and_zip() {
    let p = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let rec = bin.path().join("argv.txt");
    project(p.path());
    fake_npx(bin.path(), &rec);
    let req = ElectronBuildRequest {
        project_dir: p.path().to_path_buf(),
        target: ElectronTarget::MacZip {
            arch: MacArch::Arm64,
        },
        release: true,
    };
    let out = build_with(&req, &opts(bin.path())).await.unwrap();
    assert_eq!(out.artifact.platform, Platform::Macos);
    assert_eq!(out.artifact.path, p.path().join("dist/mac-arm64/Demo.app"));
    assert_eq!(out.artifact.bundle_id.as_deref(), Some("com.example.demo"));
    assert!(!out.artifact.signed);
    assert_eq!(
        out.zip.as_deref(),
        Some(p.path().join("dist/Demo-1.0.0-arm64-mac.zip").as_path())
    );
    assert!(out.log.contains("electron-builder"));
    let recorded = std::fs::read_to_string(&rec).unwrap();
    let dist = p.path().join("dist");
    assert!(
        recorded.starts_with(&format!(
            "--no -- electron-builder --mac zip --arm64 --publish never -c.directories.output={}",
            dist.display()
        )),
        "{recorded}"
    );
    assert!(
        recorded.contains("CSC_IDENTITY_AUTO_DISCOVERY=false CSC_LINK=\n"),
        "{recorded}"
    );
}

#[tokio::test]
async fn linux_dir_build_finds_unpacked() {
    let p = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    project(p.path());
    fake_npx(bin.path(), &bin.path().join("argv.txt"));
    let req = ElectronBuildRequest {
        project_dir: p.path().to_path_buf(),
        target: ElectronTarget::LinuxDir,
        release: false,
    };
    let mut o = opts(bin.path());
    o.out_dir = Some("out".into());
    let out = build_with(&req, &o).await.unwrap();
    assert_eq!(out.artifact.platform, Platform::Linux);
    let name = out
        .artifact
        .path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let expected = if cfg!(target_arch = "aarch64") {
        "linux-arm64-unpacked"
    } else {
        "linux-unpacked"
    };
    assert_eq!(name, expected);
    assert!(out.artifact.path.starts_with(p.path().join("out")));
    assert_eq!(out.artifact.bundle_id.as_deref(), Some("com.electron.demo"));
}

#[tokio::test]
async fn failures_are_reported() {
    let p = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    fake_npx(bin.path(), &bin.path().join("argv.txt"));
    let req = |target| ElectronBuildRequest {
        project_dir: p.path().to_path_buf(),
        target,
        release: false,
    };

    // Not an Electron project.
    assert!(matches!(
        build_with(&req(ElectronTarget::LinuxDir), &opts(bin.path())).await,
        Err(Error::Config(_))
    ));

    // electron-builder not installed.
    std::fs::write(
        p.path().join("package.json"),
        r#"{"name":"d","devDependencies":{"electron":"38"}}"#,
    )
    .unwrap();
    match build_with(&req(ElectronTarget::LinuxDir), &opts(bin.path())).await {
        Err(Error::Config(m)) => assert!(m.contains("node_modules/.bin/electron-builder"), "{m}"),
        other => panic!("{other:?}"),
    }

    project(p.path());
    // Universal off macOS.
    let uni = req(ElectronTarget::MacZip {
        arch: MacArch::Universal,
    });
    assert!(matches!(
        build_with(&uni, &opts(bin.path())).await,
        Err(Error::Unsupported { .. })
    ));

    // Builder fails.
    let mut o = opts(bin.path());
    o.extra_args = vec!["--fail".into()];
    match build_with(&req(ElectronTarget::LinuxDir), &o).await {
        Err(Error::Process { code, stderr, .. }) => {
            assert_eq!(code, Some(1));
            assert!(stderr.contains("build failed"), "{stderr}");
        }
        other => panic!("{other:?}"),
    }

    // Builder "succeeds" but produces nothing for this target.
    let mut o = opts(bin.path());
    o.extra_args = vec!["--nothing".into()];
    let mac = req(ElectronTarget::MacZip { arch: MacArch::X64 });
    assert!(matches!(
        build_with(&mac, &o).await,
        Err(Error::NotFound(_))
    ));

    // Package manager missing from PATH.
    let empty = tempfile::tempdir().unwrap();
    let o = ElectronBuildOptions {
        search_path: Some(empty.path().as_os_str().to_owned()),
        ..opts(bin.path())
    };
    assert!(matches!(
        build_with(&req(ElectronTarget::LinuxDir), &o).await,
        Err(Error::ToolMissing { .. })
    ));
}
