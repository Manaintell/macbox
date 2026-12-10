# Instant app state for agents: design

Status: proposal. It builds on the measurements in `RESULTS.md`.

## Decision

Build "instant app state" on **E2B whole-sandbox snapshots**, not on in-sandbox process
checkpointing.

- **CRIU is impossible on E2B's guest kernel.** The kernel has no `CHECKPOINT_RESTORE` and no `UNIX_DIAG`, and it has no module support.
- **DMTCP cannot run Darling.** It fails on clone with namespace flags.
- **E2B snapshots work today.** Restoring a snapshot of a fully launched Darling app gives a working app in about 1.1 s (API), about 1.7 s to the first command, and input works right away. A rollback to the same snapshot is just another restore, and each restore is isolated.

Keep a seam for a later **in-box CRIU backend**, for self-hosted Linux hosts whose kernel has
`CONFIG_CHECKPOINT_RESTORE`. It is untested and not part of the first cut.

## Concepts

- **Checkpoint:** a named, immutable image of one macbox session.
  - On E2B, this is a `createSnapshot` template: filesystem plus memory of the whole sandbox. That includes Xvfb, darlingserver, the app processes, the app's files, the `~/.darling` prefix and macbox's session `state.json`.
  - Metadata is kept by macbox: name, E2B snapshot ID, source session, app bundle id, display, window id, created-at, macbox version, template ID and envd version.
- **Session:** what an agent drives. Today it is one sandbox ID.
  - After a restore, the session **points at a new sandbox ID**.
  - The old sandbox is killed, or kept if `--keep`.
  - Callers must never cache the sandbox ID. They hold a macbox session handle, and macbox swaps the sandbox behind it.
- **Rollback:** restore the session's checkpoint again. The current sandbox is discarded.

## CLI

The existing `Snapshot` subcommand is vphone-only (`snapshot save`, a QEMU internal
snapshot). Extend it, and dispatch by backend:

```
macbox snapshot save NAME [--app BUNDLE_ID] [--wait-window TITLE] [--ttl 7d]
macbox snapshot restore NAME [--keep-current] [--count N]   # N>1 = fork-style fan-out
macbox snapshot list
macbox snapshot rm NAME
macbox boot --from-snapshot NAME       # new session straight from a checkpoint ("instant app")
```

Behavior for the darling backend when running on E2B:

1. **`save`** makes sure the app is "ready" before taking the snapshot:
   - the window is mapped (`wait_for` on the window title), and
   - the screen is quiet: two identical frames about 200 ms apart, using the existing frame diff.

   It then calls `Sandbox.createSnapshot({ name: "macbox-<project>-<NAME>" })`. That took
   0.77-0.90 s measured, and the source sandbox is paused for that long. Finally it writes the
   metadata.
2. **`restore`** calls `Sandbox.create(snapshotId, { timeoutMs, metadata })` and runs a
   readiness check in the guest:
   - X answers (`xdpyinfo`),
   - the window id from the metadata still exists,
   - darlingserver is alive.

   It then swaps the session's sandbox and kills the old one, unless `--keep-current`.
   - Expected: about 1.1 s for the API call plus about 0.3 s for the check.
   - On a failed readiness check, fall back to a cold launch and report `degraded: true`.
3. **`restore --count N`** uses `Sandbox.fork` semantics when the source is live (3 copies in 2.1-2.2 s). Otherwise it runs N parallel creates from the snapshot.
4. **Pause and resume** (`pause` about 0.6 s, `connect` about 0.5 s) only bring back the latest state, so they are not a checkpoint. Use them for idle sessions: auto-pause on timeout. Do not use them for rollback.

On a non-E2B Linux host, the darling backend returns `Unsupported("snapshot needs the E2B
runtime or a CRIU-capable kernel")`. That stays true until the CRIU backend exists.

Implementation lives in the component that owns the E2B sandbox lifecycle, not in
`macbox-darling` inside the guest. The guest cannot snapshot itself.

- The in-guest backend contributes the readiness probe and the metadata (display, window id, app pid), through a small `snapshot_prepare` / `snapshot_verify` pair.
- `snapshot_prepare` flushes app logs and `state.json` to disk.
- `snapshot_verify` checks the X server, the window and darlingserver after a restore.

## MCP tools

| Tool | Input | Output | Notes |
|---|---|---|---|
| `checkpoint` | `{ name, app?, wait_window?, ttl? }` | `{ name, snapshot_id, took_ms, screenshot? }` | Waits for a quiet screen first. Returns a small screenshot so the agent sees exactly what it saved. |
| `rollback` | `{ name? }` (default: the last checkpoint) | `{ name, took_ms, session_changed: true, degraded }` | After this, all prior element/window handles are invalid. The response says so. A later `observe` returns fresh ones. |
| `list_checkpoints` | none | `[{ name, created_at, app, size_hint_mb }]` | `size_hint_mb` = guest RAM in use at save time. E2B does not report image size. |
| `delete_checkpoint` | `{ name }` | `{ deleted }` | |

Typical agent loop for testing:

1. `checkpoint("ready")` once after launch.
2. For each test step: act, observe, assert, then `rollback("ready")`.
3. Measured cost per rollback: about 1.7 s to the first command, versus 7-15 s for a cold start.

For a tiny app, a warm relaunch (0.6-0.9 s) is cheaper than a rollback. Rollback pays off when:

- the app takes seconds to launch (3-11 s in macbox today), or
- the state to return to was built by many steps: logged in, document open, wizard half done.

The tool description should say this, so agents do not checkpoint the trivial launch state
of small apps.

## Where images live

- **E2B:** snapshots are team-scoped persistent templates (`<team>/<name>:default`), stored by E2B.
  - Name them `macbox-<project-hash>-<name>`, so different projects never collide.
  - Record them in `macbox.toml` state (`.macbox/snapshots.json`) along with their IDs.
  - `snapshot rm` and a TTL sweeper call `Sandbox.deleteSnapshot`. Snapshots are never deleted automatically; the bench showed they persist until deleted.
- **Future CRIU backend:** `<state_dir>/checkpoints/<name>/` holding the CRIU image dir, `zstd -3` compressed (DMTCP's Xvfb + client: 241 MB raw, 65 MB compressed), plus `meta.json`. Optionally upload to object storage for cross-host restore.

## Security considerations

- **Snapshots contain everything in memory and on disk.** That includes secrets the agent typed, tokens in env vars, the E2B envd access token, signing keys copied in for `macbox sign`, and app data.
  - Never take a checkpoint while signing credentials are in the sandbox. `save` refuses if `sign.api_key_file` or other secret files are present, unless `--allow-secrets`.
  - Document that checkpoint access equals full session access.
- **Scope.** Snapshots are visible to the whole E2B team. In multi-tenant macbox-server deployments:
  - use one E2B team or project per tenant, or
  - keep an allow-list mapping tenant to snapshot IDs, and never accept a raw `snapshot_id` from an agent. Agents pass names, and the server resolves them per tenant.
- **Cloned identity.** Every restore or fork starts with identical RNG state, machine-id, darlingserver state and TLS session caches.
  - This matters if the app talks to real services: duplicate session cookies and nonces.
  - After a restore, `snapshot_verify` should reseed what it can (`/etc/machine-id`; the guest kernel reseeds its RNG itself).
  - Warn when the checkpointed app has open network connections; E2B drops active connections across a snapshot.
- **Integrity.** Record template ID and envd version in the metadata, and refuse to restore across incompatible template builds. Treat snapshots as untrusted input when they come from another tenant; with the per-tenant scoping above, they never should.
- **Cost and retention.** Each snapshot is billed storage. Apply TTLs (default 7 d), a per-project cap (for example 20), and clean up in `finally` on test teardown.

## Open items

1. Measure restore latency from inside the E2B region (macbox-server co-located with E2B). About 0.3-0.5 s of the 1.7 s measured is round trip from the test client.
2. Repeat with a heavy app (3-11 s launch) to show the gap clearly.
3. A CRIU backend on a self-hosted KVM host (see `research/kvm-port`) with a full kernel: test darlingserver namespaces, unix sockets and SysV shm under `criu dump --ext-unix-sk --tcp-established` as root. It might reach the original "well under a second" goal.
