//! Runs against a **real** macbox-host when `MACBOX_HOST_URL` and `MACBOX_HOST_TOKEN` are
//! set (skipped otherwise). Safe on any host: it only creates and deletes its own workspace.
//!
//! ```sh
//! MACBOX_HOST_TOKEN=$(openssl rand -hex 32) macbox-host --listen 127.0.0.1:17420 --data-dir /tmp/mbx &
//! MACBOX_HOST_URL=http://127.0.0.1:17420 MACBOX_HOST_TOKEN=... cargo test -p macbox-hostclient --test real_host -- --nocapture
//! ```
//!
//! On a host without Xcode the build job must fail cleanly with `xcodebuild_unavailable`;
//! with Xcode the (deliberately invalid) project makes xcodebuild fail with `build_failed`.

use macbox_hostclient::*;

fn client() -> Option<HostClient> {
    match HostClient::from_env() {
        Ok(c) => Some(c),
        Err(_) => {
            eprintln!("MACBOX_HOST_URL / MACBOX_HOST_TOKEN not set; skipping real-host test");
            None
        }
    }
}

#[tokio::test]
async fn real_host_workspace_upload_and_build() {
    let Some(c) = client() else { return };
    let health = c.healthz().await.unwrap();
    eprintln!("healthz: {health:?}");
    let info = c.info().await.unwrap();
    eprintln!(
        "info: host {} os {} arch {} simctl={} ws={:?}",
        info.host_version,
        info.os_version,
        info.arch,
        info.simulator.simctl_available,
        info.workspaces
    );
    let ws_info = info.workspaces.clone().expect("host has workspace support");

    // Simulator routes: either a device list or 503 simctl_unavailable.
    match c.list_devices().await {
        Ok(d) => eprintln!("devices: {}", d.len()),
        Err(e) => {
            eprintln!("devices: {e}");
            assert_eq!(e.code(), Some("simctl_unavailable"));
        }
    }
    // UI routes need TCC grants; without them the host answers 403.
    match c
        .ui_tree(&UiTarget::app("com.apple.finder"), Some(1), Some(10))
        .await
    {
        Ok(t) => eprintln!("ui tree: {} nodes", t.node_count),
        Err(e) => eprintln!("ui tree: {e}"),
    }

    // Wrong token is rejected.
    let bad = HostClient::new(c.base_url(), "x".repeat(40)).unwrap();
    assert_eq!(bad.info().await.unwrap_err().code(), Some("unauthorized"));

    // Project tree: tiny fake Xcode project.
    let proj = tempfile::tempdir().unwrap();
    let p = proj.path();
    std::fs::create_dir_all(p.join("Demo.xcodeproj")).unwrap();
    std::fs::create_dir_all(p.join("Demo")).unwrap();
    std::fs::write(
        p.join("Demo.xcodeproj/project.pbxproj"),
        "// not a real project\n",
    )
    .unwrap();
    std::fs::write(
        p.join("Demo/App.swift"),
        "@main struct App { static func main() {} }\n",
    )
    .unwrap();
    std::fs::write(
        p.join(format!("Demo/{}.swift", "Long".repeat(40))),
        "// long path (pax)\n",
    )
    .unwrap();

    let ws = c.create_workspace(Some("real-host-test")).await.unwrap();
    eprintln!("workspace {} at {}", ws.id, ws.src_path);
    let result = async {
        let files = sync::collect(p, "", &[]).unwrap();
        let r1 = release::sync_files(&c, &ws.id, &files, true, ws_info.max_upload_bytes)
            .await
            .unwrap();
        eprintln!("first sync: {r1:?}");
        assert_eq!(r1.files_uploaded, 3);
        let r2 = release::sync_files(&c, &ws.id, &files, true, ws_info.max_upload_bytes)
            .await
            .unwrap();
        eprintln!("second sync: {r2:?}");
        assert_eq!((r2.files_uploaded, r2.unchanged), (0, 3));

        // The host rejects a path-traversal archive (hand-made header: our writer refuses).
        let mut evil = sync::TarWriter::new();
        evil.append("ok.txt", b"x", false).unwrap();
        let mut tar = evil.finish();
        tar[..6].copy_from_slice(b"../ok\0");
        let sum: u32 = tar[..512]
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    b as u32
                }
            })
            .sum();
        tar[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        let e = c.upload_tar(&ws.id, tar).await.unwrap_err();
        eprintln!("traversal upload: {e}");
        assert_eq!(e.code(), Some("invalid_archive"));

        // Build via the release flow (require_xcode=false so it reaches the host job).
        let mut o = ReleaseOptions::new(c.clone(), p, "Demo");
        o.workspace_id = Some(ws.id.clone());
        o.require_xcode = false;
        o.on_log = Some(std::sync::Arc::new(|t: &str| eprint!("[log] {t}")));
        match release_with_report(o).await {
            Err(HostError::BuildFailed { job_id, error, .. }) => {
                eprintln!("build job {job_id} failed as expected: {error}");
                if ws_info.xcodebuild_available {
                    assert!(error.starts_with("build_failed"), "{error}");
                } else {
                    assert!(error.starts_with("xcodebuild_unavailable"), "{error}");
                }
                let j = c.get_job(&job_id).await.unwrap();
                assert_eq!(j.kind, "build");
                assert_eq!(j.workspace_id.as_deref(), Some(ws.id.as_str()));
            }
            other => panic!("expected the build to fail, got {other:?}"),
        }
        assert!(c.list_artifacts(&ws.id).await.unwrap().is_empty());
    };
    result.await;
    c.delete_workspace(&ws.id).await.unwrap();
    assert_eq!(
        c.get_workspace(&ws.id).await.unwrap_err().code(),
        Some("not_found")
    );
}
