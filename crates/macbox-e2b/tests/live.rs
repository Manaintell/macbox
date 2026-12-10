//! Live E2B test (needs network and a key in E2B_API_KEY or ~/.e2b/config.json):
//!
//! ```sh
//! cargo test -p macbox-e2b --test live -- --ignored --nocapture
//! ```
//!
//! Starts a background process, checkpoints, restores twice and checks that the
//! process (memory state) and a file (disk state) came back, then deletes
//! everything under a random tag. Template: `MACBOX_E2B_TEMPLATE` (default
//! `macbox-darling-6g`; any template works). The full Darling app flow is
//! `examples/e2b_snapshot.rs`.

use std::time::Duration;

use macbox_e2b::{AppReadySession, E2bClient, PrepareSpec, ProjectTag, SessionOptions};

#[tokio::test]
#[ignore = "talks to the real E2B API"]
async fn live_checkpoint_restore_rollback() {
    let client = E2bClient::from_env().expect("E2B key");
    let template =
        std::env::var("MACBOX_E2B_TEMPLATE").unwrap_or_else(|_| "macbox-darling-6g".into());
    let tag = ProjectTag::new(&format!(
        "lt{}",
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    ))
    .unwrap();
    let mut opts = SessionOptions::new(tag.clone());
    opts.sandbox_ttl = Duration::from_secs(600);
    opts.mcp_cmd = None; // the template need not have macbox; the example covers MCP
    let opts2 = opts.clone();

    // A daemon whose state lives only in memory: it counts up in a shell variable.
    let launch = "echo disk-state > /tmp/state.txt; \
                  setsid bash -c 'n=0; while true; do n=$((n+1)); echo $n > /tmp/counter; sleep 0.2; done' \
                  </dev/null >/dev/null 2>&1 & sleep 1; cat /tmp/counter";
    let mut spec = PrepareSpec::new(template, None, launch);
    spec.ready_cmd = Some("pgrep -f 'while true' >/dev/null".into());
    spec.settle = Duration::from_millis(200);

    let (mut s, prep) = AppReadySession::prepare(client.clone(), opts, spec)
        .await
        .expect("prepare");
    eprintln!("prepare: {prep:?}");
    let result = async {
        let cp = s.checkpoint("base").await?;
        eprintln!("checkpoint: {}", cp.snapshot_name);
        // Name -> snapshot resolution through the real listing.
        let found = AppReadySession::find_checkpoint(&client, &tag, "base").await?;
        assert_eq!(found.snapshot_id, cp.snapshot_id);
        for i in 0..2 {
            let r = if i == 0 {
                s.restore("base").await?
            } else {
                s.rollback().await?
            };
            eprintln!("restore {i}: {r:?}");
            assert_eq!(r.verified, Some(true), "daemon alive after restore");
            let o = s
                .run(
                    "cat /tmp/state.txt; sleep 0.5; cat /tmp/counter",
                    Duration::from_secs(30),
                )
                .await?;
            assert!(o.stdout.starts_with("disk-state\n"), "{o:?}");
            let n: u64 = o
                .stdout
                .lines()
                .nth(1)
                .unwrap_or("0")
                .trim()
                .parse()
                .unwrap_or(0);
            assert!(
                n > 0,
                "counter keeps running in the restored sandbox: {o:?}"
            );
        }
        // A second session from a "fresh process": by tag + name, metadata from inside.
        let (s2, r2) = AppReadySession::from_checkpoint(
            client.clone(),
            opts2,
            "base",
            Some("pgrep -f 'while true' >/dev/null".into()),
        )
        .await?;
        assert_eq!(r2.verified, Some(true));
        let meta = s2
            .envd()
            .read_file(macbox_e2b::session::CHECKPOINT_FILE, None)
            .await?;
        let meta: serde_json::Value = serde_json::from_slice(&meta).unwrap();
        assert_eq!(meta["tag"], tag.as_str());
        assert_eq!(meta["name"], "base");
        // TTL cleanup keeps young resources (2 sandboxes, 1 snapshot) ...
        let keep = AppReadySession::cleanup(&client, &tag, Duration::from_secs(3600)).await?;
        eprintln!("cleanup(1h): {keep:?}");
        assert!(keep.sandboxes_killed.is_empty() && keep.snapshots_deleted.is_empty());
        assert_eq!((keep.kept_sandboxes, keep.kept_snapshots), (2, 1));
        // ... and ttl=0 removes exactly them (uses the state filter + listing for real).
        let gone = AppReadySession::cleanup(&client, &tag, Duration::ZERO).await?;
        eprintln!("cleanup(0): {gone:?}");
        assert_eq!(
            (gone.sandboxes_killed.len(), gone.snapshots_deleted.len()),
            (2, 1)
        );
        assert!(gone.errors.is_empty());
        Ok::<_, macbox_e2b::E2bError>(())
    }
    .await;
    let closed = s.close(true).await;
    let swept = AppReadySession::cleanup(&client, &tag, Duration::ZERO).await;
    eprintln!("close: {closed:?}\nsweep: {swept:?}");
    result.expect("flow");
    // Unfiltered listing: nothing with this tag is left.
    let all = client
        .list_sandboxes(&macbox_e2b::ListSandboxes::default())
        .await
        .unwrap();
    assert!(
        !all.iter()
            .any(|sb| sb.metadata.as_ref().and_then(|m| m.get("macbox-tag"))
                == Some(&tag.to_string()))
    );
    let snaps = client.list_snapshots(None, None).await.unwrap();
    assert!(!snaps
        .iter()
        .any(|sn| sn.snapshot_id.contains(&format!("macbox-{tag}-"))));
    assert!(
        AppReadySession::find_checkpoint(&client, &tag, "base")
            .await
            .is_err(),
        "snapshot deleted"
    );
}
