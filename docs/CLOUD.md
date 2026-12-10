# Cloud sandboxes: app-ready E2B snapshots from the host

`crates/macbox-e2b` controls E2B from the host, in Rust. An agent or orchestrator can launch
a Mac app in a Darling sandbox once, checkpoint it, and then get an "app-ready" sandbox
back in about 1-2 s whenever it wants. A cold start takes 7-15 s.

It has three layers:

| Layer | Type | What it does |
|---|---|---|
| Control plane | `E2bClient` | Create sandboxes from a template or snapshot, list them by metadata, kill, set the timeout, pause, resume (connect), and create, list, delete and fork snapshots |
| In-sandbox | `EnvdClient` | Run commands (collected output or streamed, with the exit code), read and write files, and upload a tar tree |
| Long-lived processes | `EnvdClient::spawn` / `attach` / `send_stdin` / `kill_process` | A process with stdin open and a streamed output, re-attachable after a restore |
| Persistent channel | `McpSession` | One `macbox mcp` per sandbox, JSON-RPC over that one stream (`call_tool`) |
| Workflow | `AppReadySession` | `prepare`, `checkpoint`, `restore`, `rollback`, `cleanup`, `tool` (over the MCP channel) |

Design and measurements: `research/snapshot/DESIGN.md` and `research/snapshot/RESULTS.md`.
This crate implements that design.

## Quick start

```rust
use macbox_e2b::*;
use std::time::Duration;

let client = E2bClient::from_env()?;                       // key: E2B_API_KEY or ~/.e2b/config.json
let opts = SessionOptions::new(ProjectTag::new("myproj")?);
let mut spec = PrepareSpec::new("macbox-darling-6g", Some("NotesApp.app".into()), LAUNCH_CMD);
spec.ready_cmd = Some("DISPLAY=:99 xdotool search --onlyvisible --name 'macbox Notes' | grep -q .".into());

let (mut s, _prep) = AppReadySession::prepare(client.clone(), opts, spec).await?;
s.checkpoint("ready").await?;            // about 0.8-1.1 s; the source sandbox keeps running
// ... agent acts on s.envd() ...
let r = s.rollback().await?;             // new sandbox from "ready"; the old one is killed
println!("{} ms to first command", r.first_command_ms);
s.close(true).await;                     // kill the sandbox, delete this session's snapshots
AppReadySession::cleanup(&client, &ProjectTag::new("myproj")?, Duration::from_secs(7 * 86400)).await?;
```

To restore from a new process that did not take the checkpoint, use
`AppReadySession::from_checkpoint(client, opts, "ready", ready_cmd)`. It looks the snapshot
up by tag and name.

### `prepare`

`prepare(template, app_bundle_path, launch_cmd)` is `PrepareSpec::new(...)` plus optional
fields. It runs these steps in order:

1. Create a sandbox. It gets the metadata `macbox`, `macbox-tag`, `macbox-app` and `macbox-created`.
2. Wait for envd.
3. Upload `uploads` and the local `.app`. Each tree goes up as one tar: one request plus `tar -x`, and file modes are kept.
4. Run each `setup` command. Use this for provisioning or an in-sandbox build.
5. Run `launch_cmd`. It must return once the window is up.
6. Run `ready_cmd`, then wait `settle` (default 1.5 s).

If any step fails, the sandbox is killed before the error is returned.

`launch_cmd` must not leave a daemon attached to its stdout or stderr. If it does, the envd
stream never ends. Redirect the daemon: `setsid Xvfb ... </dev/null >log 2>&1 &`.

### `checkpoint(name)`

1. Runs `ready_cmd`, and refuses to continue if it fails.
2. Writes `/home/user/.macbox/checkpoint.json` (`{macbox, app, created, tag, name, source_sandbox}`) into the sandbox, so this metadata travels inside the snapshot.
3. Calls `createSnapshot` with the name `macbox-<tag>-<created_unix>-<name>`.

### `restore(name)` and `rollback()`

`restore(name)` creates a sandbox from the newest snapshot with that tag and name. It sets
`macbox-checkpoint` in the sandbox metadata. Then it:

1. waits for the first command,
2. runs `ready_cmd`,
3. swaps the session onto the new sandbox, and
4. kills the old sandbox, unless `keep_previous` is set.

The session's sandbox ID changes on every restore, so never cache it.

`rollback()` restores the session's most recent checkpoint.

### `cleanup(tag, ttl)`

`cleanup` kills sandboxes whose `macbox-tag` matches the tag, and deletes snapshots whose
name parses to that tag, when they are older than `ttl`. `Duration::ZERO` removes all of
them. It never touches anything outside the tag.

## Security

- **The API key comes only from `E2B_API_KEY` or `~/.e2b/config.json` (`projectApiKey`)**, in that order (`auth::resolve_api_key`, a pure function).
  - It is held in `Secret`, whose `Debug` and `Display` print `***`.
  - It is sent only as the `X-API-KEY` header, marked sensitive, and never to envd.
  - Error messages are built from response bodies only. A bad config file is reported by line and column, never by content.
  - Tests check that neither the key nor the envd token appears in `Debug` output or error strings.
- **The envd access token** comes back from create and connect. It has the same protections and is sent only as `X-Access-Token`.
- **Scoping.** E2B snapshots carry no user metadata: the request is `{name, memory}` and the response is `{snapshotID, names}`. So the project tag goes into the name.
  - The tag is `[a-z0-9]{1,20}`. Checkpoint names are `[a-z0-9][a-z0-9-]{0,39}`.
  - Restore, list and cleanup only resolve names that parse to the caller's tag. Agents pass names, never raw snapshot IDs.
  - Snapshots are visible to the whole E2B team. Use one tag per tenant or project, or one E2B team per tenant.
- **Snapshots hold everything in the sandbox's memory and disk.** Never checkpoint while signing keys or other secrets are inside. See `research/snapshot/DESIGN.md`, "Security considerations".
- **Leaks.**
  - Every sandbox gets a TTL (`SessionOptions::sandbox_ttl`, default 30 min).
  - Snapshots persist until deleted. Use `close(true)` or `cleanup(tag, ttl)`, and run `--sweep TAG` after a crash.

## Live results (2026-12-10, template `macbox-darling-6g`, laptop client to E2B)

The run was `cargo run -p macbox-e2b --example e2b_snapshot`. It builds
`examples/darling-notes` in the sandbox with `runtime/scripts/mac-cc` and `mac-bundle`,
launches it on Xvfb `:99` under Darling, checkpoints, then restores 3 times. After each
restore it types a unique token and checks for `ADD <token>` in the app log.

| Step | Time |
|---|---|
| `prepare` total: create, upload 4 trees as 4 tars (143 tar entries), Darling setup, build, launch | 20.3 s |
| create sandbox / first command | 1.71 s / 0.62 s |
| upload (4 tar requests + `tar -x`) | 3.0 s |
| `setup-sandbox.sh` (Darling prefix + corecrypto fix) / `mac-cc` + `mac-bundle` | 5.8 s / 1.7 s |
| launch (Xvfb + darling boot + app to window) | 5.7 s (time to window 4.2 s) |
| `checkpoint` (`createSnapshot` API) | **0.78 s** |

| Restore | `create` from snapshot | first command (from the create call) | window check | total ready | input proven |
|---|---|---|---|---|---|
| 1 (`restore("ready")`, first restore of a new snapshot) | 1.59 s | 2.57 s | 0.77 s | 3.34 s | `ADD r0...`, 1 ADD line |
| 2 (`rollback()`) | 1.35 s | 1.96 s | 0.53 s | 2.49 s | `ADD r1...`, 1 ADD line |
| 3 (`rollback()`) | 0.93 s | **1.41 s** | 0.67 s | 2.08 s | `ADD r2...`, 1 ADD line |

- **Input works at once after each restore.** Typing plus "Add note" showed up in the log within the probe's 1.25-1.32 s, and most of that is the probe's own sleeps and typing.
- **Each restore is isolated.** It shows exactly one `ADD` line, its own.
- **Cleanup by ID left nothing.** After `close(true)` plus a tag sweep, the run listed 0 sandboxes and 0 snapshots for the tag.
- **The ignored live test passed.** It is `cargo test -p macbox-e2b --test live -- --ignored`. It checkpoints a background counter process plus a file and restores twice; the process was alive with its in-memory state each time. Then it exercises the listing-based paths for real:
  - `find_checkpoint` resolved the name to the same snapshot ID;
  - `from_checkpoint` opened a second session and read `checkpoint.json` back from inside the restored sandbox;
  - `cleanup(tag, 1h)` kept 2 sandboxes and 1 snapshot and removed nothing;
  - `cleanup(tag, 0)` killed exactly those 2 sandboxes and deleted the 1 snapshot;
  - an unfiltered listing afterwards showed nothing with the tag.
- **`--smoke` covers the rest of the control plane live:** command exit code and stdout/stderr, a 70 KB binary file round trip, list by metadata, set timeout, pause (0.85 s; a second pause returns "already paused"), connect/resume (0.40 s, file intact), fork ×1 (1.43 s, file present in the fork), kill (a second kill returns false).

Verified live:

- every `E2bClient` call except `get_sandbox`: create (from a template and from a snapshot), list with the metadata and state filters, kill, set timeout, pause, connect, create/list/delete snapshot, fork;
- `EnvdClient`: `Start` (collected and long-lived), `Connect`, `SendInput`, `StreamInput`, file read and write;
- every `AppReadySession` method.

Exercised only against the mock server: `get_sandbox` and `SendSignal` (`kill_process`, `McpSession::close`).

These numbers match the JS bench in `research/snapshot/RESULTS.md`: create about 1.1 s
median and first command about 1.7 s median. About 0.3-0.6 s of each number is the round
trip from the client to E2B.

## Persistent MCP channel (`McpSession`)

**Bottom line: the channel does not make a single call faster from a laptop.** The ~300 ms
per action is the network round trip to the sandbox, not process start-up. What the channel
does buy is pipelining: 5 requests in flight cost the same ~285 ms as one. See the
measurements below.

Each `commands.run` starts a new process (`bash -l -c`) and opens a new stream. `McpSession`
instead starts `macbox mcp` **once** per sandbox as a long-lived envd process with stdin open:

- **Start:** `process.Process/Start` with `stdin: true` and no `Connect-Timeout-Ms`, so the stream has no deadline. envd sends `keepalive` events every 50 s.
- **Request:** one JSON-RPC line per call. There are two input modes:
  - **Default: `process.Process/SendInput`.** A Connect *unary* call per line: `Content-Type: application/json`, body `{"process":{"pid":N},"input":{"stdin":<base64>}}`. This is the SDK's `sendStdin`. Each call is a separate HTTP request, so concurrent requests are not ordered.
  - **`McpSession::use_stream_input(true)`: one `process.Process/StreamInput` request for the whole session.** This is the SDK's `streamInput` / `CommandInputHandle`. It is a Connect client stream over HTTP/2. The body is a stream of frames: `{"start":{"process":{"pid":N}}}`, then `{"data":{"input":{"stdin":<base64>}}}` per line, and `{"keepalive":{}}` every 50 s. Writes are ordered, and no HTTP request is made per call.
- **Response:** read from the already open output stream, split into lines, and matched by JSON-RPC `id`. Lines can arrive split over several stdout events.
- **Close:** `process.Process/SendSignal` `{"process":{"pid":N},"signal":"SIGNAL_SIGKILL"}`.

`AppReadySession` uses it by default:

- `SessionOptions::mcp_cmd` defaults to `DEFAULT_MCP_CMD` (`exec macbox --backend darling mcp`).
- `prepare` starts it after launch, so the server is in the checkpoint.
- `tool(name, args)` calls over it, and re-attaches once if the stream dropped.
- If it cannot start, the session still works without it: `PrepareReport::mcp_error` says why, and restores do not retry it. Set `mcp_required` to fail `prepare` instead.
  - Only the mock covers a template without `macbox` on the PATH. Every live run either uploaded the binary or turned the channel off.

**Snapshots drop connections but not the process.** The `macbox mcp` process and envd's process table come back from memory, so the channel re-attaches to the *same* pid with `process.Process/Connect` and proves it with an MCP `ping`. If that fails, it starts a fresh server.

- After `checkpoint`, the source sandbox's stream is re-opened.
- After `restore` or `rollback`, the stream is re-opened in the new sandbox. Every live restore re-attached (`mcp_reattached: true`). That costs **0.71-0.81 s more per restore**, reported as `RestoreReport::mcp_reattach_ms`; `total_ms` does not include it.
- `checkpoint.json` records the server's pid, so `from_checkpoint` in a fresh process re-attaches too. Live: `reattached=true` in 0.71 s, and a `status` call then succeeded.

To drive an app launched on an existing display (as in the example), run
`macbox --backend darling boot` with `MACBOX_DARLING_DISPLAY=:99` before `exec ... mcp`
(the example's `MCP_CMD`). Without the boot step, every tool answers "darling backend is not booted".

### Per-call latency: channel vs `commands.run` (client side, laptop to E2B)

Measured with `examples/e2b_snapshot.rs --macbox-bin <linux macbox>` on the restored sandbox,
with the Notes app on `:99`. Each figure is n = 20 after 2 warmups, the median (p95) over two
complete runs (runs 10 and 12; runs 3, 6 and 7 agree within ±15 ms). A run with per-sandbox envd
hosts (`MACBOX_E2B_ENVD_ROUTING=direct`) gave the same numbers.

| Call | median | p95 | Notes |
|---|---|---|---|
| `commands.run("true")` | 300-307 ms | 320-331 ms | pure transport: a new process and a new stream |
| MCP `ping`, `SendInput` | 297-304 ms | 308-314 ms | pure transport: one request plus one stream event |
| MCP `ping`, `StreamInput` | 284 ms | 286 ms | no HTTP request per call |
| **5 concurrent MCP `ping`s, `StreamInput`** | **272-285 ms in total** | 288 ms | **pipelined: 5 calls for one round trip** |
| MCP `status` | 292-299 ms | 310 ms | |
| MCP `type_text` ("x") | 296-310 ms | 313-328 ms | |
| MCP `tap`, `SendInput` / `StreamInput` | 394-408 ms / 389 ms | 418-445 ms / 395 ms | about 100 ms is the backend's post-click settle delay |
| `commands.run("macbox ... tap")` (CLI) | 408-420 ms | 445-448 ms | |
| `commands.run("xdotool ... click")` | 405-420 ms | 424-446 ms | |
| MCP `screenshot` | 402-420 ms | 420-478 ms | **the PNG comes back in the response** (about 17 KB) |
| `commands.run("macbox ... screenshot -o f")` | 396-398 ms | 455-519 ms | the image is still in the sandbox: a `files.read` costs about 300 ms more |
| MCP `ui_tree` | n/a | | unsupported by the darling backend (no accessibility bridge) |
| MCP `observe`, `act` | not measured | | the `macbox` build used (from the perf baseline) does not list them |

**What this means.** The ~300 ms per action seen from this client is the round trip through
E2B's proxy to the sandbox node, not process start-up.

- TCP to the E2B edge takes about 36 ms, but a bare `GET /health` on the envd host takes 170-340 ms.
- A stdin probe (`--stdin-probe`: `cat` with a write echoed back) took 7 ms after a 277 ms `SendInput`, and 293-310 ms per line over `StreamInput`.
- Process spawn inside the sandbox costs only a few ms (`research/perf/BASELINE.md`).

So one call costs one round trip plus the tool's own work on either path. To get well under
300 ms per action:

1. **Pipeline or batch.** Over `StreamInput`, 5 in-flight requests take one round trip. An `act` tool (several steps in one request, in newer `macbox` builds) does the same.
2. **Take results inline.** A screenshot then costs one round trip instead of two.
3. **Run the orchestrator near E2B**, where the round trip is small. Then saving the login shell and spawn per action starts to matter.

### Open issue: occasional lost call

In 3 of 14 live channel runs, one `tools/call` got no answer within 60 s (none in the last 6 runs):

- Each time it was the second `screenshot`, once with direct routing.
- Each time, about 39 KB of stdout had arrived and the output stream was still open.
- A `ping` sent after the timeout did not answer either.
- Inside the sandbox, `macbox mcp` was idle: its stdin reader thread was in `pipe_read`, no child process was running, and its log was empty.

So either the line never reached the server's stdin, or the server stopped reading it. Which
of the two is not yet known (`--bench` now records the server's `/proc/<pid>/io` around a raw
stdin write when this happens).

A timeout reports whether the stream is alive and how many stdout bytes arrived. Callers
should treat a timeout as "channel suspect": call `reattach`, or start a new server.

## Wire protocol (sources)

Everything was read from the e2b JS SDK, `e2b@2.67.1`, `node_modules/e2b/dist/`:

- `index.js` for the request shapes:
  - class `SandboxApi` (`src/sandbox/sandboxApi.ts` region),
  - `ConnectionConfig`,
  - the `Sandbox` constructor,
  - `Commands.start`, `Filesystem.read` and `Filesystem.write`,
  - `authenticationHeader`.
- `index.d.ts` for the bundled OpenAPI types: `interface paths`, `components.schemas`, and the envd `/files` paths.
- the protobuf descriptors embedded in `index.js` (`file_process_process`, `file_filesystem_filesystem`), decoded with the bundled `@bufbuild/protobuf`.
- `@connectrpc/connect/dist/cjs/protocol-connect/{request-header,end-stream}.js` for the Connect framing.

### Control plane: `https://api.<domain>`

The domain is `E2B_DOMAIN`, default `e2b.app`, or set `E2B_API_URL` directly. Every request
carries the header `X-API-KEY`.

| Call | Request | Answer |
|---|---|---|
| create (template or snapshot) | `POST /v2/sandboxes` `{templateID, timeout(s), metadata, envVars?, autoPause?}` | 201 `Sandbox{sandboxID, templateID, envdVersion, envdAccessToken, domain}` |
| info | `GET /sandboxes/{id}` | `SandboxDetail` |
| list | `GET /v2/sandboxes?metadata=<urlencoded k=v&..>&state=running,paused&limit=&nextToken=` | `ListedSandbox[]`; the next page is in the `x-next-token` header |
| kill | `DELETE /sandboxes/{id}` | 204; 404 means it was already gone |
| timeout | `POST /sandboxes/{id}/timeout` `{timeout}` | 204 |
| pause | `POST /sandboxes/{id}/pause` `{}` | 204; 409 means already paused |
| resume / connect | `POST /v2/sandboxes/{id}/connect` `{timeout}` | 200 if running, 201 if resumed, with a `Sandbox` |
| snapshot | `POST /sandboxes/{id}/snapshots` `{name}` | `SnapshotInfo{snapshotID: "<team>/<name>:default", names}` |
| list snapshots | `GET /snapshots?sandboxID=&name=&limit=&nextToken=` | `SnapshotInfo[]` |
| delete snapshot | `DELETE /templates/{snapshotID}` (path-encoded, so `/` becomes `%2F` and `:` becomes `%3A`) | 204; 404 means gone |
| fork | `POST /sandboxes/{id}/fork` `{count, timeout}` | `[{sandbox} \| {error}]` |

Timeouts are whole seconds, rounded up. Errors use the `Error` schema
`{code, message, error_code?}` and map to `E2bError::Api` or `E2bError::NotFound`.

### envd: the in-sandbox daemon on port 49983

For E2B's own domains, the base URL is the shared host `https://sandbox.<domain>`, with the
headers `E2b-Sandbox-Id: <id>` and `E2b-Sandbox-Port: 49983`. This is what the SDK does in
Node, and it lets one connection pool serve every restored sandbox. For other domains the
base is `https://49983-<id>.<domain>`. `E2B_SANDBOX_URL` overrides both.

Every envd request also carries `X-Access-Token: <envdAccessToken>`.

#### Commands

Commands use Connect-RPC with the JSON codec, server streaming:
`POST /process.Process/Start`.

Request headers:

- `Content-Type: application/connect+json`
- `Connect-Protocol-Version: 1`
- `Connect-Timeout-Ms`
- `Keepalive-Ping-Interval: 50`
- `Authorization: Basic base64("user:")`

The body is one frame (`[flags u8][len u32 BE][json]`):

```
{"process":{"cmd":"/bin/bash","args":["-l","-c",CMD],"envs":{..},"cwd"?:..},"stdin":false}
```

The response is a stream of frames:

```
{"event":{"start":{"pid"}}}
{"event":{"data":{"stdout"|"stderr": base64}}}
{"event":{"keepalive":{}}}
{"event":{"end":{"exitCode"?, "exited", "status", "error"?}}}
```

The stream ends with a frame that has flag `0x02`: `{}` or `{"error":{code,message}}`.

- **Zero values are left out.** proto3 JSON omits them, so a clean exit has no `exitCode` field at all.
- **Frames split across HTTP chunks.** They are buffered until complete.
- **A stream that ends without an `end` event is an error.**
- **A plain 502 from the proxy** means the sandbox is gone.

#### Files

- `GET /files?path=&username=` returns the file's bytes. 404 means the file is not found.
- `POST /files?path=&username=` takes `multipart/form-data` with the part `name="file"`. It creates parent directories and replaces any existing file.

## Tests

| Run | What it covers |
|---|---|
| `cargo test -p macbox-e2b` | 21 unit tests and 13 mock-server tests on `127.0.0.1:0` |
| `cargo test -p macbox-e2b --test live -- --ignored` | Live E2B; needs a key |
| `cargo run -p macbox-e2b --example e2b_snapshot [-- --smoke \| --stdin-probe \| --sweep TAG \| --restores N --json FILE --macbox-bin PATH --bench N]` | Live E2B: the full Darling app flow, plus the channel benchmark when a Linux `macbox` build is given (`--macbox-bin` or `MACBOX_LINUX_BIN`) |

Unit tests cover:

- key resolution and redaction,
- timeout rounding,
- the encoding of metadata queries and path segments,
- Connect frames split across chunks,
- zero-value end events,
- the multipart body,
- the ustar writer,
- the name grammar.

The mock-server tests check method, raw path, query, headers and body for:

- every control-plane call, including paging and the 404 and 409 cases,
- the envd stream: `end-stream` errors, the proxy 502, a missing `end` event, and the client deadline,
- file read and write,
- a full `AppReadySession` run: `prepare`, `checkpoint`, `restore`, `rollback`, `find_checkpoint`, `from_checkpoint`, a tag-scoped `cleanup` that leaves other tags alone, a TTL `cleanup`, and the kill on a failed `prepare`,
- the `StreamInput` request frames,
- `McpSession` against a fake `macbox mcp`: handshake, a tool call whose response line is split over two stdout events, a dropped stream (calls fail fast), re-attach through `Connect` (not a restart), and `SendSignal` on close.

## Wiring into the `macbox` CLI (later)

`crates/macbox-cli` already has `snapshot save NAME`, which is vphone only (a QEMU internal
snapshot). The plan, following `research/snapshot/DESIGN.md`, is to dispatch on the backend
when the session runs on E2B:

| CLI | Calls |
|---|---|
| `macbox snapshot save NAME [--ttl 7d]` | `AppReadySession::checkpoint(NAME)` |
| `macbox snapshot restore NAME [--keep-current]` | `restore(NAME)`; set `SessionOptions::keep_previous` from the flag |
| `macbox snapshot list` | `E2bClient::list_snapshots` filtered by `names::parse_snapshot_name` for the project tag |
| `macbox snapshot rm NAME` | `find_checkpoint` then `E2bClient::delete_snapshot` |
| `macbox snapshot gc [--ttl 7d]` | `AppReadySession::cleanup(tag, ttl)` |
| `macbox boot --from-snapshot NAME` | `AppReadySession::from_checkpoint` |

The CLI integration still needs these pieces:

1. **Add the dependency.** Add `macbox-e2b.workspace = true` to `crates/macbox-cli/Cargo.toml`. This also silences the "unused workspace dependency" warning at the root.
2. **Choose a project tag.** Derive it from `macbox.toml`, for example a short hash of the project path or an explicit `[cloud] tag = "..."`. It must match `[a-z0-9]{1,20}`.
3. **Keep the current sandbox ID in session state.** Store it in `.macbox/state.json` and update it after every restore. This replaces the in-process `AppReadySession`.
   - A CLI process can rebuild the session with `from_checkpoint`.
   - A later patch should add `AppReadySession::attach(client, opts, sandbox_id)`, which calls `connect_sandbox` to reuse a running sandbox.
4. **Map the MCP tools from DESIGN.md.** `checkpoint`, `rollback`, `list_checkpoints` and `delete_checkpoint` map onto the same calls.

## Limits and notes

- **A restore always lands in a new sandbox ID.** Resume (`pause` + `connect_sandbox`) keeps the ID, but it brings back only the *latest* state, so it is not a rollback.
- **The first restore of a new snapshot is slower:** about 1.4-2.0 s versus about 1.0-1.2 s for later ones.
- **The Notes demo has a focus bug:** it accepts one Add per app instance. Probe each restored instance only once.
- **HTTP is 1.1 only.** The workspace builds `reqwest` without default features, so there is no HTTP/2, and connections are pooled per host. The shared envd host means restores reuse one TLS connection.
