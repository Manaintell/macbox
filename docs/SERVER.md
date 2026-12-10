# macboxd: the macbox HTTP daemon

`macboxd` (crate `macbox-server`) serves macbox over an HTTP JSON API so many clients can share one
build/device host. Clients include AI agents in Linux sandboxes, CI jobs and people. Each client
holds its own **sessions**. A session is one `DeviceBackend`: vphone, a local iOS Simulator, a
Simulator on a remote Mac over SSH, or a Linux Electron build. Clients can also run **builds** in
directories the operator allows.

`macbox serve` runs the same daemon in-process (`--server-config`, `--listen`, `--data-dir`,
`--insecure-dev`). For deploying it on a Linux VM (systemd, TLS proxy, tokens) see
[DEPLOY.md section 3](DEPLOY.md#3-macboxd-on-a-linux-vm).

The endpoints mirror the `DeviceBackend` trait and the `macbox-mcp` tools. If you know
`macbox screenshot` or the MCP `tap` tool, you already know `GET .../screenshot` and `POST .../tap`.

> **Status.** The router, auth, limits, reaper, uploads, builds, metrics and streaming mount are
> covered by tests that use fake devices and a fake build runner. The binary has been run on
> loopback: it refuses to start without tokens, enforces auth and shuts down cleanly on SIGTERM.
> Nothing has been tested against a real vphone VM, a real Simulator or a real build toolchain
> through the daemon yet.

## Contents

- [Running](#running)
- [Authentication](#authentication)
- [Errors](#errors)
- [Endpoints](#endpoints): [ops](#ops), [sessions](#sessions), [device](#device-operations),
  [install](#install), [streaming](#streaming), [builds](#builds)
- [Configuration](#configuration)
- [Limits, timeouts, reaper](#limits-timeouts-and-the-reaper)
- [Logs and metrics](#logs-and-metrics)
- [Deployment](#deployment): [systemd](#systemd), [Docker](#docker), [TLS](#tls-via-a-reverse-proxy)
- [Security notes](#security-notes)

## Running

```sh
# Pick a token (>= 16 chars) and start on 127.0.0.1:7700.
export MACBOXD_TOKEN="$(openssl rand -hex 32)"
macboxd --config /etc/macboxd/macboxd.toml

# Local experiments only: no token at all.
macboxd --insecure-dev --data-dir /tmp/macboxd
```

| Flag | Meaning |
|---|---|
| `-c, --config <FILE>` | `macboxd.toml` (all fields optional; see [Configuration](#configuration)) |
| `--listen <ADDR>` | overrides `listen` |
| `--data-dir <DIR>` | overrides `data_dir` |
| `--insecure-dev` | start with no tokens; every request is owner `insecure-dev` |
| `--log-format json\|text` | stderr log format (default `json`) |
| `--hash-token` | read a token on stdin, print its sha256 hex hash and exit |

`RUST_LOG` controls verbosity (default `info`). Builds with `--no-default-features` can drop the
`vphone` backend (`vphone` sessions then return 501) and the `stream` mount.

## Authentication

Every `/v1/...` request needs `Authorization: Bearer <token>`. `/metrics` needs it too, unless
`public_metrics = true`. `/healthz` and `/readyz` never need it.

Where tokens come from (both sources may be used together):

- `MACBOXD_TOKENS_FILE`: one `<sha256-hex> [label]` per line. `#` comments and blank lines are
  ignored. The label (1-64 chars of `[A-Za-z0-9-_.@]`) names the **owner**. Without a label, the
  owner is `token<line>`.
- `MACBOXD_TOKEN`: one plaintext token, hashed at startup. Its owner is `default`. `macboxd`
  and `macbox serve` remove it from their environment before starting any thread, so builds and
  other child processes do not inherit it.

```sh
printf %s "$TOKEN" | macboxd --hash-token        # or: printf %s "$TOKEN" | sha256sum
echo "<hash> alice" >> /etc/macboxd/tokens
```

The daemon keeps only hashes. It compares every hash in constant time and never logs tokens or
query strings. It refuses to start with no tokens unless `--insecure-dev` is given.

**Owners are isolated.** Sessions and builds belong to the owner that created them. Another
owner's id returns `404`, the same as an id that does not exist.

**Browsers and the live stream.** A browser cannot attach an `Authorization` header to a WebSocket
or an `<img>`. On stream routes only (`/v1/sessions/{id}/stream/...`), macboxd also accepts:

- an `?access_token=<token>` query parameter. On success the response sets an `HttpOnly`,
  `SameSite=Strict` cookie `macboxd_token` scoped to `Path=/v1/sessions/{id}/stream`. The viewer's
  own requests (`ws`, `frame`) then authenticate with that cookie. The parameter is removed before
  the request reaches the stream router.
- that cookie.

A token in a URL can end up in browser history and proxy logs. Prefer short-lived tokens for
viewers, and make sure your reverse proxy does not log query strings.

## Errors

Every error response is JSON:

```json
{
  "error": { "kind": "not_found", "message": "no session 'abc'", "hint": "..." },
  "request_id": "6f1c...-..."
}
```

`hint` is optional. `request_id` is the same as the `x-request-id` response header. Errors that
axum itself raises are converted to this format too: malformed JSON, unknown fields, bad query
parameters, unknown routes, wrong methods and oversized bodies.

| `macbox_core::Error` | HTTP | `kind` |
|---|---|---|
| `Config` (bad argument, bad override) | 400 | `config` |
| `NotFound` | 404 | `not_found` |
| `Unsupported` | 501 | `unsupported` |
| `Protocol`, `Json` (device sent bad data) | 502 | `protocol` |
| `Process` (external command failed) | 502 | `process` |
| `ToolMissing` | 503 | `tool_missing` |
| `Timeout` | 504 | `timeout` |
| `Io` | 500 | `io` |

Errors that come from the API itself:

| Situation | HTTP | `kind` |
|---|---|---|
| malformed JSON / unknown field / bad query | 400 | `bad_request` |
| missing or wrong token | 401 | `unauthorized` (with `WWW-Authenticate: Bearer`) |
| build `project_dir` outside the allowed roots, or containing `..` | 403 | `forbidden` |
| unknown session / build / route | 404 | `not_found` |
| wrong method | 405 | `method_not_allowed` |
| installing a build that is not `succeeded`; creating a session for a device another session already uses | 409 | `conflict` |
| body over a limit | 413 | `payload_too_large` |
| session limit reached | 429 | `limit_exceeded` |
| shutting down | 503 | `unavailable` |
| request exceeded its server-side timeout | 504 | `timeout` |

The examples below assume:

```sh
export M=http://127.0.0.1:7700 AUTH="Authorization: Bearer $MACBOXD_TOKEN"
```

## Endpoints

### Ops

| Method | Path | Auth | Response |
|---|---|---|---|
| GET | `/healthz` | no | `200 {"status":"ok","version":"0.1.0"}` (liveness: the process is serving) |
| GET | `/readyz` | no | `200 {"status":"ready","sessions":N}`, or `503 unavailable` while shutting down or if `data_dir` is gone |
| GET | `/metrics` | yes, unless `public_metrics` | Prometheus text, `text/plain; version=0.0.4` (see [Logs and metrics](#logs-and-metrics)) |

### Sessions

#### `POST /v1/sessions`

Request:

```json
{ "backend": "vphone" | "sim" | "sim-ssh" | "electron",
  "config": { "vphone": { "memory_mb": 6144 } } }
```

`config` is optional. It is a partial `macbox.toml`, deep-merged over the server's `[macbox]`
defaults. Every leaf must be allowed by `allowed_config_overrides`. The merged result must still be
a valid `MacboxConfig`: unknown keys and wrong types return `400 config`.

Backends:

- `vphone`: `VphoneBackend::new(config.vphone)`.
- `sim`: `SimctlBackend::local(config.remote.simulator)`.
- `sim-ssh`: `SimctlBackend::ssh(config.remote)`. Needs `[macbox.remote] host`, otherwise `400`.
- `electron`: `ElectronBackend::new(ElectronBackendConfig::default())` (macbox-electron). It runs a
  Linux Electron build (`linux-unpacked/`, the default output of an Electron `POST /v1/builds`)
  under `$DISPLAY` or a private Xvfb and drives it over CDP. Points are CSS pixels and
  `button` returns `501`. Capped at 4 live sessions by default
  (`limits.max_sessions_per_backend.electron`). Builds without the `electron` cargo feature
  return `501 unsupported`.

Creating a session builds the backend object but does not boot it. Call `boot`.

Response `201`:

```json
{ "id": "0a331cf0-...", "backend": "sim", "backend_name": "local-sim", "owner": "alice",
  "created_at": 1796901005, "idle_secs": 0, "in_flight": 0,
  "stream": "/v1/sessions/0a331cf0-.../stream/" }
```

`stream` is `null` when the server was built without streaming.

Two live sessions may not drive the same device. A device is identified by:

- vphone: `vphone.vm_dir`;
- sim: `remote.simulator`;
- sim-ssh: `remote.host`, `remote.port` and `remote.simulator`.

An unset simulator means "the first booted one", which is a single shared device. A second session
for the same device returns `409 conflict`. Pass a different `config.remote.simulator`, for example
`{"remote":{"simulator":"iPhone 17 Pro"}}`, to run several simulator sessions side by side.

Errors: `400 config` (unknown backend, override not allowed, numeric override out of range:
`vphone.boot_timeout_secs` 1..86400, `vphone.memory_mb` 256..1048576, `vphone.cpus` 1..256,
`vphone.tb_size_mb` 1..65536), `409 conflict` (device in use, or still shutting down after its
previous session was deleted or reaped), `429 limit_exceeded`, `501 unsupported`,
`503 unavailable` (shutting down).

```sh
curl -sX POST $M/v1/sessions -H "$AUTH" -d '{"backend":"vphone"}'
```

#### `GET /v1/sessions`

Returns `{"sessions": [<session>...]}`: the caller's own sessions, oldest first.

```sh
curl -s $M/v1/sessions -H "$AUTH"
```

#### `GET /v1/sessions/{id}`

Returns the session object, or `404`. Reading it does not reset the idle clock.

#### `DELETE /v1/sessions/{id}`

Shuts the backend down (bounded to 120 s) and deletes the session directory. The session is
removed even if the shutdown fails. The session disappears from the API at once; requests still
running on it (a boot, an install) are cancelled and answer `409 conflict`, and the backend is
shut down only after they have returned (bounded to 30 s). The teardown runs on its own, so it
completes even if the client disconnects or the request times out; until it has, the device
stays reserved (a new session for it gets `409`) and counts against the limits. The idle reaper
and daemon shutdown work the same way, and daemon shutdown waits for teardowns in progress.

```json
{ "id": "...", "deleted": true, "shutdown": { "ok": false, "error": "..." } }
```

```sh
curl -sX DELETE $M/v1/sessions/$ID -H "$AUTH"
```

### Device operations

All paths are under `/v1/sessions/{id}`. Coordinates are device **points**, not screenshot pixels.
On an iPhone, pixels = points x 3. Arguments are checked before the device is touched: NaN,
infinite or negative coordinates, empty strings and out-of-range durations return `400 config`.
Each call is bounded server-side, mirroring macbox-mcp: 120 s for ordinary operations, 600 s for
install, and `vphone.boot_timeout_secs + 120` s for boot.

| Method | Path | Body / query | Success response |
|---|---|---|---|
| POST | `/boot` | none | `{"ok":true,"status":{BackendStatus}}`. Idempotent; a cold vphone boot can take many minutes |
| GET | `/status` | none | `{"backend","platform","ready","detail"}` |
| POST | `/shutdown` | none | `{"ok":true}`. Stops the device but keeps the session |
| POST | `/launch` | `{"bundle_id":"com.example.App"}` | `{"ok":true,"bundle_id":...}` |
| POST | `/terminate` | `{"bundle_id":"..."}` | `{"ok":true,"bundle_id":...}` |
| GET | `/screenshot` | none | image bytes with `Content-Type: image/png` or `image/jpeg` (vphoned sends JPEG, simctl/WDA send PNG), plus `X-Image-Width` and `X-Image-Height` in pixels (0 if unknown) |
| POST | `/tap` | `{"x":215,"y":480}` | `{"ok":true}` |
| POST | `/swipe` | `{"x1":200,"y1":700,"x2":200,"y2":200,"duration":0.3}` (`duration` in seconds, optional, 0 < d <= 60) | `{"ok":true}` |
| POST | `/type` | `{"text":"hello"}` (1 to 10000 chars) | `{"ok":true,"chars":5}` |
| POST | `/button` | `{"name":"home"}` (`home`, `power`, `volume-up`, `volume-down`) | `{"ok":true}` |
| GET | `/ui-tree?depth=25&raw=false` | `depth` 0-500 (default 25); `raw=true` returns the unpruned `UiNode` | `{"total","shown","truncated","hidden","depth","tree"}`; with `raw`: `{"total","tree"}` |
| GET | `/logs?process=MyApp&seconds=5&limit=200` | all optional. `seconds` is in (0, 60] (default 5); `limit` is 1-5000 (default 200) | `{"count","seconds","lines":[{"timestamp"?,"level"?,"process"?,"message"}]}` (newest last) |

The pruned `ui-tree` format is the one macbox-mcp uses. Invisible subtrees are dropped and
unlabeled single-child wrappers are collapsed. `frame` is `[x,y,w,h]`, and labelled nodes have a
`center` `[x,y]` you can pass straight to `/tap`.

Common errors: `404` (no such session, or app not found), `501 unsupported` (for example
`ui-tree` and `type` on vphone without WebDriverAgent, or `tap` on simctl), `502`, `504`.

```sh
curl -sX POST $M/v1/sessions/$ID/boot -H "$AUTH"
curl -s  $M/v1/sessions/$ID/screenshot -H "$AUTH" -o shot.jpg
curl -sX POST $M/v1/sessions/$ID/tap -H "$AUTH" -d '{"x":215,"y":480}'
curl -sX POST $M/v1/sessions/$ID/swipe -H "$AUTH" -d '{"x1":200,"y1":700,"x2":200,"y2":200}'
curl -sX POST $M/v1/sessions/$ID/type -H "$AUTH" -d '{"text":"hello"}'
curl -sX POST $M/v1/sessions/$ID/button -H "$AUTH" -d '{"name":"home"}'
curl -s "$M/v1/sessions/$ID/ui-tree?depth=10" -H "$AUTH"
curl -s "$M/v1/sessions/$ID/logs?process=HelloIOS&seconds=10" -H "$AUTH"
curl -sX POST $M/v1/sessions/$ID/launch -H "$AUTH" -d '{"bundle_id":"com.example.HelloIOS"}'
```

### Install

`POST /v1/sessions/{id}/install` accepts three body types:

1. **Raw upload** (any `Content-Type` other than JSON or multipart). The file name comes from the
   `?filename=` query parameter or the `X-Filename` header (default `upload.ipa`).
2. **Multipart** (`multipart/form-data`). The first part with a filename, or the part named
   `file`, is used.
3. **A finished build** (`application/json`): `{"build_id": "<id>"}`. This installs the artifact
   produced by `POST /v1/builds`. The build must belong to the caller and must have `succeeded`;
   otherwise the response is `404` or `409 conflict`.

Uploads are streamed to `<data_dir>/sessions/<id>/uploads/<name>` through a temporary file. A byte
counter enforces `limits.max_upload_bytes` (default 2 GiB) even without a `Content-Length`. If the
limit is exceeded the response is `413` and nothing is left behind. File names are reduced to a safe
basename: directories are dropped, characters outside `[A-Za-z0-9._-]` become `_`, leading dots are
removed, and the length is capped at 128. An empty upload returns `400`.

An `.ipa` is treated as iOS. Any other file uses the session's platform. A `.app` is a directory and
cannot be uploaded: build it on the server (`POST /v1/builds`) and install it by `build_id`, or
upload an `.ipa`.

Response:

```json
{ "ok": true, "installed": { "source": "upload", "file": "HelloIOS.ipa", "bytes": 1234567,
                             "platform": "ios", "bundle_id": null } }
```

For a build install, `installed` is `{"source":"build","build_id":...,"platform":...,"bundle_id":...}`.

```sh
curl -sX POST "$M/v1/sessions/$ID/install?filename=HelloIOS.ipa" -H "$AUTH" \
     -H 'Content-Type: application/octet-stream' --data-binary @xtool/HelloIOS.ipa
curl -sX POST $M/v1/sessions/$ID/install -H "$AUTH" -F file=@xtool/HelloIOS.ipa
curl -sX POST $M/v1/sessions/$ID/install -H "$AUTH" -H 'Content-Type: application/json' \
     -d "{\"build_id\":\"$BUILD\"}"
```

### Streaming

The macbox-stream router is mounted for each session at `/v1/sessions/{id}/stream/`. Each session
has one latest-frame poller, and it only takes screenshots while someone is watching.

| Method | Path | What |
|---|---|---|
| GET | `/v1/sessions/{id}/stream` | `308` redirect to `.../stream/`, keeping the query; the viewer's relative URLs need the trailing slash |
| GET | `.../stream/` | self-contained HTML viewer (canvas, click-to-tap, text box, no CDN). `?scale=3` sets the pixel-to-point divisor |
| GET | `.../stream/frame` | latest frame with its real mime type; `X-Frame-Seq`, `X-Frame-Width`, `X-Frame-Height`; `503 {"error"}` before the first frame |
| GET | `.../stream/mjpeg` | `multipart/x-mixed-replace; boundary=macboxframe`. JPEG frames form a classic MJPEG stream. PNG backends send `image/png` parts, which Chromium and Safari may not render |
| GET | `.../stream/ws` | WebSocket. Each server message is binary: a 16-byte header (`seq u64 BE`, `width u32 BE`, `height u32 BE`) followed by the image bytes. The client sends JSON input: `{"type":"tap","x","y"}`, `{"type":"swipe","x1","y1","x2","y2","duration"}`, `{"type":"text","text"}` or `{"type":"button","name"}`, and gets `{"ok":bool,"error"?}` back for each |

Stream routes have no server-side request timeout: they are long-lived. When a session is deleted,
reaped or shut down, its stream is cut off: viewers that are still connected get errors for
captures and input, and can no longer reach the device, even if another session later gets it. Opening a stream refreshes
the session's idle clock, but an open viewer does not keep the session alive by itself. Use the
API, or raise `session_idle_timeout_secs`, for long watch-only sessions.

```sh
# Browser:
open "$M/v1/sessions/$ID/stream/?scale=3&access_token=$MACBOXD_TOKEN"
# One frame:
curl -s $M/v1/sessions/$ID/stream/frame -H "$AUTH" -o frame.img
```

### Builds

#### `POST /v1/builds`

```json
{ "project_dir": "/srv/projects/hello-ios", "release": false, "ipa": true,
  "kind": "xtool-ios", "platform": "ios" }
```

Only `project_dir` is required. `kind` is optional (`xtool-ios`, `swiftpm-macos`, `cargo-macos` or
`electron`) and is auto-detected when omitted; an Electron `package.json` is checked first.
`platform` is optional (`ios`, `macos`, `linux`); a project that cannot build for it is refused
with `400`. Electron projects build an unpacked Linux build by default (install it into an
`electron` session) or, with `"platform": "macos"`, an unsigned `.app`. Builds are never signed
by macboxd.

`project_dir` must be an absolute path with no `..` components. After symlinks are resolved it must
lie inside one of `allowed_build_roots`. The comparison is by path component, so `/srv/projects-x`
is not inside `/srv/projects`. If no roots are configured, every build is refused. Failures:
`400` (relative path, not a directory, unknown kind), `403 forbidden` (outside the roots or `..`),
`404` (does not exist under a root).

The build runs in the background. Response `202`: `{"id":"...","state":"queued"}`. At most
`limits.max_concurrent_builds` builds run at the same time; the others wait in `queued`. Each
build is bounded by macbox-build's 30-minute timeout plus 60 s.

#### `GET /v1/builds/{id}`

```json
{ "id": "...", "owner": "alice", "state": "queued|running|succeeded|failed",
  "project_dir": "/srv/projects/hello-ios", "release": false, "ipa": true,
  "created_at": 1796901005, "started_at": 1796901005, "finished_at": 1796901100,
  "artifact": { "path": ".../xtool/HelloIOS.ipa", "platform": "ios", "bundle_id": null, "signed": false },
  "error": null }
```

When the state is `failed`, `error` is `{"kind","message"}`. The kinds are those in
[Errors](#errors), plus `aborted` when the server shut down during the build.

#### `GET /v1/builds`

Returns `{"builds":[...]}`: the caller's retained jobs, oldest first. The newest
`limits.max_retained_builds` jobs are kept; unfinished jobs are never dropped.

```sh
BUILD=$(curl -sX POST $M/v1/builds -H "$AUTH" -d '{"project_dir":"/srv/projects/hello-ios","ipa":true}' | jq -r .id)
curl -s $M/v1/builds/$BUILD -H "$AUTH"
```

## Configuration

`macboxd --config macboxd.toml`. Every field is optional. The defaults are shown below:

```toml
listen = "127.0.0.1:7700"
data_dir = "/var/lib/macboxd"          # sessions/<id>/uploads live here; cleared at startup
allowed_build_roots = []               # absolute dirs; empty = builds disabled
public_metrics = false                 # true = /metrics needs no token
# Dotted MacboxConfig keys clients may override per session (a prefix like "vphone" allows the whole section):
allowed_config_overrides = ["vphone.memory_mb", "vphone.cpus", "vphone.accel", "vphone.gfx",
                            "vphone.snapshot", "vphone.boot_timeout_secs", "remote.simulator"]

[limits]
max_sessions = 8
max_sessions_per_owner = 4
session_idle_timeout_secs = 1800       # 0 disables the reaper
reaper_interval_secs = 30
max_upload_bytes = 2147483648          # 2 GiB
max_json_bytes = 1048576               # every other body
request_timeout_secs = 180             # ordinary requests
long_request_timeout_secs = 10800      # boot, install, session create/delete, device shutdown
max_concurrent_builds = 2
max_retained_builds = 200
shutdown_grace_secs = 10

[limits.max_sessions_per_backend]
vphone = 1                             # all vphone sessions share one VM dir / QMP socket / CID
electron = 4                           # each session runs an Electron app (plus Xvfb)

# Session defaults: the same schema as macbox.toml.
[macbox.vphone]
vm_dir = "/var/lib/macbox/vphone/vm"
[macbox.remote]
host = "ci@build-mac.local"
```

`OSXCROSS_ROOT`, `MACBOX_REMOTE_HOST`, `MACBOX_VPHONE_MEMORY_MB` and `MACBOX_VPHONE_CPUS` override
the embedded `[macbox]` table, as they do for the CLI.

## Limits, timeouts and the reaper

- **Session limits** are checked, and a slot reserved, before the backend is created. Concurrent
  creations therefore cannot overshoot a limit, and a failed creation frees its slot and its
  directory.
- **vphone sessions share host state.** Every vphone session uses the configured `vm_dir`, QMP
  socket and vsock CID, so two of them would drive (and shut down) the same VM. The default
  `max_sessions_per_backend.vphone = 1` prevents that. Raise it only if you give sessions distinct
  VMs.
- **Request timeouts** are enforced in middleware. `long_request_timeout_secs` applies to
  `POST /v1/sessions`, `DELETE /v1/sessions/{id}` and `POST .../boot|install|shutdown`. Stream
  routes have no timeout. Every other route uses `request_timeout_secs`. When a timeout fires the
  response is `504 timeout`; the device operation is cancelled but may already have taken effect.
- **Body limits:** `max_json_bytes` applies to every body, except `install`, which uses
  `max_upload_bytes`.
- **Idle reaper:** every `reaper_interval_secs`, sessions idle for `session_idle_timeout_secs` are
  shut down and their directories deleted. A session only counts as idle if no request is in
  flight, so a 30-minute boot is never reaped while it runs. The clock restarts when a request
  ends.
- **Graceful shutdown** (SIGTERM or Ctrl-C):
  1. `/readyz` turns 503 and new sessions are refused.
  2. New connections stop being accepted.
  3. Open connections get `shutdown_grace_secs` to finish (open MJPEG and WebSocket viewers are
     cut off after that).
  4. The reaper stops and running builds are aborted, which kills their child processes.
  5. Every session's backend is shut down (120 s each, all at the same time).

## Logs and metrics

Logs go to stderr as JSON lines by default (`--log-format text` for humans). Each request logs
`request_id`, `method`, `route` (the matched pattern), `path` (no query string), `status`,
`latency_ms` and `owner`. Server errors (5xx) log at `WARN`. A client-supplied `x-request-id` is
kept if it is 1-128 characters of `[A-Za-z0-9-_.:]`; otherwise a UUID is generated. Either way it
is echoed in the `x-request-id` response header and in error bodies.

`GET /metrics` returns:

```
macboxd_http_requests_total{method="POST",route="/v1/sessions/{id}/tap",status="200"} 12
macboxd_http_request_duration_seconds_bucket{route="/v1/sessions/{id}/tap",le="0.005"} 3
...
macboxd_http_request_duration_seconds_bucket{route="/v1/sessions/{id}/tap",le="+Inf"} 12
macboxd_http_request_duration_seconds_sum{route="/v1/sessions/{id}/tap"} 0.84
macboxd_http_request_duration_seconds_count{route="/v1/sessions/{id}/tap"} 12
macboxd_sessions_active{backend="vphone"} 1
macboxd_sessions_created_total 7
macboxd_sessions_reaped_total 2
macboxd_builds{state="running"} 1
```

Label values are bounded whatever clients send: `route` is the matched route pattern (or
`unmatched`), and `method` is one of the standard methods or `other` for any extension method.

Buckets (in seconds) are 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1, 2.5, 5, 10, 30, 60, 300 and
+Inf. Routes are labelled by pattern, so session ids never become labels. Requests that match no
route are labelled `route="unmatched"`.

## Deployment

> The snippets below are **untested examples**. Adapt them to your host and check them before
> relying on them.

macboxd speaks plain HTTP. Keep it on loopback (the default) or a private interface, and terminate
TLS in a reverse proxy.

### systemd

```ini
# /etc/systemd/system/macboxd.service
[Unit]
Description=macbox daemon (macboxd)
After=network-online.target
Wants=network-online.target

[Service]
User=macbox
Group=macbox
# Prefer the tokens file: it holds only hashes. (MACBOXD_TOKEN is removed from the daemon's
# environment at startup, but stays readable in the process's initial environment.)
# vphone needs KVM / vhost-vsock access when enabled:
SupplementaryGroups=kvm
Environment=MACBOXD_TOKENS_FILE=/etc/macboxd/tokens
Environment=RUST_LOG=info
ExecStart=/usr/local/bin/macboxd --config /etc/macboxd/macboxd.toml
KillSignal=SIGTERM
# shutdown_grace_secs + time for backends to shut down (up to 120 s):
TimeoutStopSec=180
Restart=on-failure
StateDirectory=macboxd
NoNewPrivileges=true
ProtectSystem=strict
# Builds write into the project dirs (allowed_build_roots) and use the Swift SDK and caches in
# the service user's home (~/.swiftpm, ~/.cargo); sim-ssh needs ~/.ssh. Keep the home visible
# and list everything that must be writable:
ProtectHome=false
ReadWritePaths=/var/lib/macboxd /var/lib/macbox /srv/projects /home/macbox /tmp
PrivateTmp=false

[Install]
WantedBy=multi-user.target
```

```sh
install -m 0600 -o macbox /dev/null /etc/macboxd/tokens
printf %s "$TOKEN" | macboxd --hash-token | sed 's/$/ alice/' >> /etc/macboxd/tokens
systemctl daemon-reload && systemctl enable --now macboxd
journalctl -u macboxd -f
```

`PrivateTmp=false` matters because the default vphone sockets live in `/tmp`. If you move them
under `data_dir`, you can turn `PrivateTmp` on.

### Docker

The sandbox image (`docker/Dockerfile`) already contains the build toolchain. Add the daemon:

```dockerfile
FROM macbox-sandbox
COPY target/release/macboxd /usr/local/bin/macboxd
EXPOSE 7700
ENTRYPOINT ["/usr/local/bin/macboxd", "--config", "/etc/macboxd/macboxd.toml"]
```

```sh
docker run -d --name macboxd \
  -p 127.0.0.1:7700:7700 \
  -v /etc/macboxd:/etc/macboxd:ro \
  -v macboxd-data:/var/lib/macboxd \
  -v /srv/projects:/srv/projects \
  -e MACBOXD_TOKENS_FILE=/etc/macboxd/tokens \
  --stop-timeout 180 \
  macboxd
```

Inside a container, set `listen = "0.0.0.0:7700"` in the config. Publish the port only on loopback,
or only to the proxy network. vphone in a container needs QEMU with the `vsock-uds` build and
usually `--device /dev/kvm` (see the vphone docs). `docker stop` sends SIGTERM, which triggers the
graceful shutdown above.

### TLS via a reverse proxy

Caddy (automatic certificates; streaming and WebSockets work out of the box):

```
macbox.example.com {
    reverse_proxy 127.0.0.1:7700 {
        flush_interval -1        # do not buffer MJPEG
    }
}
```

Caddy does not write access logs unless a `log` directive is present. If you add one, filter out
the `access_token` query parameter (see Caddy's `filter` log encoder) or log no URIs at all.

nginx (`log_format` must be at `http` level):

```nginx
# http { ... }
log_format noquery '$remote_addr [$time_local] "$request_method $uri" $status $request_time';

server {
    listen 443 ssl http2;
    server_name macbox.example.com;
    ssl_certificate     /etc/ssl/macbox.crt;
    ssl_certificate_key /etc/ssl/macbox.key;

    client_max_body_size 2g;              # match limits.max_upload_bytes
    proxy_read_timeout   3h;              # long boots/installs (limits.long_request_timeout_secs)
    proxy_request_buffering off;          # stream uploads straight through

    # Don't log ?access_token=... (stream viewers): $uri has no query string.
    access_log /var/log/nginx/macbox.log noquery;

    location / {
        proxy_pass http://127.0.0.1:7700;
        proxy_set_header Host $host;
        proxy_set_header X-Request-Id $request_id;
    }
    location ~ ^/v1/sessions/[^/]+/stream/ {
        proxy_pass http://127.0.0.1:7700;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_buffering off;              # MJPEG
        proxy_read_timeout 1h;
    }
}
```

## Security notes

- A token holder can boot and drive devices, upload and install apps, and build anything under
  `allowed_build_roots`. Building runs the project's own build scripts (SwiftPM plugins,
  `build.rs`), so it executes code from those directories. Only allow roots whose contents you
  trust that token holder to run.
- `allowed_config_overrides` is deliberately narrow. Do not allow these keys:
  - `vphone.vphone_dir` and `vphone.extra_qemu_args`: they choose what gets executed.
  - `remote.*` host and identity keys: they reach other machines with the daemon's SSH keys.
  - `sign.*`: it reads arbitrary key files.
- Session directories and uploads are under `data_dir` and are deleted with the session, and at
  startup.
- `MACBOXD_TOKEN` is convenient. The daemon removes it from its environment at startup (and
  build commands drop it explicitly), so children no longer inherit it, but code running as the
  daemon's Unix user can still read the environment the process was started with (`ps -E`,
  `/proc/<pid>/environ`). Use `MACBOXD_TOKENS_FILE` (hashes only) in production.
- The viewer cookie is `HttpOnly; SameSite=Strict` but not `Secure` (so it also works over plain
  `http://127.0.0.1`). Behind TLS, the proxy can add `Secure`, for example with nginx's
  `proxy_cookie_flags macboxd_token secure;`.
- Tokens: use at least 32 random bytes, keep one per client (labels give owner isolation and
  readable logs), and rotate by editing the tokens file and restarting.
