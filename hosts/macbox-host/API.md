# macbox-host HTTP API (v1)

This document is the contract for the Rust client. The single source of truth in code is
`API.router(_:)` in `Sources/MacboxHostCore/API/Routes.swift`. The test
`RoutesTests.everyDocumentedRouteIsRegistered` fails if a route appears here (as a
`### \`METHOD /path\`` heading) but is not registered, or the other way round.

## Conventions

| Topic | Rule |
|---|---|
| Transport | HTTP/1.1 over TCP. There is no TLS (see README "Security model"). One request per connection: every response carries `Connection: close`. |
| Auth | `Authorization: Bearer <token>` is required on every route except `GET /healthz`. A missing or wrong token gets `401 unauthorized` plus `WWW-Authenticate: Bearer realm="macbox-host"`. Auth is checked before route matching, so an unauthenticated caller gets `401` for unknown paths (instead of `404`) and for wrong methods (instead of `405`), and cannot probe which routes exist. |
| Browser requests | Refused with `403 cross_origin_forbidden`, in every mode and before auth: any request carrying an `Origin` header, or a `Sec-Fetch-Site` header other than `none`. No legitimate client of this API is a web page, and browsers attach `Origin` to every cross-origin `POST`, including `no-cors` ones. Without auth (`--insecure-dev`) the `Host` header must also name loopback (`127.0.0.1`, `localhost`, `[::1]`, any port), otherwise `403 invalid_host`. That blocks DNS rebinding. |
| Request id | Send `X-Request-Id` (1-128 chars of `[A-Za-z0-9-_.:]`) and the server echoes it back. Otherwise the server generates a lowercase UUID. It appears in every response header, in every error body (`error.request_id`) and in every log line. |
| Bodies | JSON with `Content-Type: application/json` (parameters such as `charset` are allowed). Any other content type gets `415`, and so does a non-empty body with **no** `Content-Type` header. An empty body counts as `{}`, so endpoints whose fields are all optional accept no body. Only `Content-Length` bodies are accepted: `Transfer-Encoding` (chunked) gets `411 length_required`. |
| Keys | All JSON keys are `snake_case`. Optional fields are left out when unset (not sent as `null`). Unknown request fields are ignored. |
| Deadlines | A handler that exceeds the deadline gets `504` even when it is blocked in framework callbacks. The underlying operation is cancelled cooperatively and may still complete in the background; re-read the resource to see its final state. |
| Limits | Request bodies are capped at 1 MiB (`--max-body-bytes`), except the two upload routes `PUT /v1/workspaces/:id/files` and `POST /v1/workspaces/:id/manifest`, which are capped at 64 MiB (`--max-upload-bytes`) and get 600 s (`--upload-timeout`) instead of the read timeout once auth has passed. Bodies are checked against `Content-Length` before the body is read: over the cap gets `413`. Headers are capped at 16 KiB and 100 lines: over either gets `431`. The request head must arrive within 10 s (`--head-timeout`, capped at the read timeout) and the whole request within 30 s (`--read-timeout`), or the server answers `408`. Auth and the browser checks run as soon as the head is complete, before the body is read, so an unauthenticated request gets its `401` without the server waiting for or buffering the body. Handlers have 300 s (`--request-timeout`) before `504 timeout`. Every connection beyond 64 concurrent ones gets `503 too_many_connections`, and so does every connection beyond 16 concurrent ones from a single non-loopback IP (`--max-connections-per-peer`). Loopback peers are exempt from the per-IP cap because all local and SSH-tunnelled clients share 127.0.0.1. |
| `Expect: 100-continue` | Supported. `100 Continue` is sent only when the head passes the limits above and the auth and browser checks. |
| `HEAD` | Allowed on every `GET` route. It returns the GET headers with no body. |
| Timestamps | ISO-8601 UTC, e.g. `2026-12-10T10:29:40Z`. |
| Binary responses | Screenshots are returned as raw `image/png` bytes, not JSON. |

### Error envelope

Every non-2xx response, except `100 Continue`, has this body:

```json
{"error": {"code": "vm_limit_exceeded", "message": "human readable", "request_id": "…"}}
```

Clients must branch on `code` and never on `message`.

| HTTP | `code` | Meaning |
|---|---|---|
| 400 | `bad_request` | Validation failed (bad id, path, enum or range). |
| 400 | `invalid_json` | The body is not valid JSON, or a required field is missing or has the wrong type. The `message` names the field. |
| 401 | `unauthorized` | The bearer token is missing or wrong. |
| 403 | `cross_origin_forbidden` | The request came from a browser (it has an `Origin` header, or `Sec-Fetch-Site` is not `none`). |
| 403 | `invalid_host` | `--insecure-dev` only: the `Host` header is not a loopback name. |
| 403 | `accessibility_not_granted` | Accessibility (TCC) has not been granted to the binary. |
| 403 | `screen_recording_not_granted` | Screen Recording (TCC) has not been granted to the binary. |
| 404 | `not_found` | Unknown route, or the image, session, job, device, app or window does not exist. |
| 405 | `method_not_allowed` | Known path, wrong method. The `Allow` header lists the valid methods. |
| 408 | `request_timeout` | The request was not received within the read timeout. |
| 409 | `invalid_state` | The lifecycle call is not valid in the session's current state. |
| 409 | `session_active` | Deleting a running session requires `?force=true`. |
| 409 | `image_in_use` / `image_busy` | Deleting an image that has sessions, or is still installing. |
| 409 | `image_not_ready` | Creating a session from an image that is installing or failed. |
| 409 | `no_saved_state` | `restore-state` was called with no saved state. |
| 409 | `stale_ref` | The element ref no longer resolves, or the element at its path is now a different one: re-query. |
| 409 | `vm_stopped` | The VM stopped or failed (guest shutdown, VM error) while the lifecycle call was in progress. The session keeps the `stopped` or `error` state that the stop produced. |
| 409 | `activation_failed` | The target app could not be brought to the front, or it lost focus while text was being typed. No input (or no further input) was sent. |
| 409 | `point_outside_target` | The tap point is not over a visible window of the target app after activating it, for example because another app's window covers it. No click was sent. |
| 409 | `build_in_progress` | The workspace has a running build; uploads, manifests, deletes and new builds wait for it. |
| 409 | `already_exists` | The clone destination already exists (internal; should not happen). |
| 411 | `length_required` | Chunked bodies are not supported. |
| 413 | `payload_too_large` | The body is over the limit. |
| 415 | `unsupported_media_type` | The body is not declared as `application/json`, or a non-empty body has no `Content-Type`. |
| 400 | `invalid_archive` | The upload is not an acceptable tar archive (see *Upload rules*). |
| 422 | `action_failed` | The AX action is unsupported and there is no click fallback. |
| 422 | `device_frame_unknown` | The Simulator device screen could not be located: pass `screen_frame`. |
| 422 | `save_restore_failed` | Virtualization refused to save or restore (`VZErrorSave`/`VZErrorRestore`). |
| 429 | `build_limit_exceeded` / `workspace_limit_exceeded` | Too many concurrent builds (`--max-concurrent-builds`) or workspaces (`--max-workspaces`). |
| 429 | `vm_limit_exceeded` | The host already runs its maximum number of macOS VMs (≤ 2). Retry later or stop another session. |
| 431 | `headers_too_large` | The request headers are over the limit. |
| 500 | `internal` | Unexpected failure; see the logs for the request id. |
| 501 | `not_implemented` | Unsupported HTTP method. |
| 502 | `simctl_failed` | `simctl` exited non-zero; `message` carries its stderr (≤ 2000 chars). |
| 503 | `virtualization_unsupported` | Not Apple silicon, or the binary lacks the virtualization entitlement. |
| 503 | `simctl_unavailable` | Full Xcode is not installed or not selected. |
| 503 | `tool_unavailable` | A helper binary could not be executed. |
| 503 | `clone_unsupported` | The data dir is not on the same APFS volume as the image. |
| 503 | `workspaces_disabled` | The daemon was started without a workspace manager. |
| 503 | `disk_full` | No space left on the volume. |
| 503 | `restore_image_unavailable` / `restore_image_unsupported` | The IPSW lookup failed, or the IPSW is not supported on this host. |
| 503 | `hardware_model_unsupported` | The image's hardware model cannot run on this host. |
| 503 | `shutting_down` / `too_many_connections` | The server is draining or saturated. |
| 504 | `timeout` | The handler or subprocess exceeded its deadline. |
| 505 | `http_version_not_supported` | The request was not HTTP/1.x. |

---

## Health and info

### `GET /healthz`

Needs no auth. It is a liveness probe and does no I/O.

`200`:
```json
{"status": "ok", "version": "0.1.0"}
```

### `GET /v1/info`

Host capabilities and permission status.

`200`:
```json
{
  "api_version": "v1",
  "host_version": "0.1.0",
  "os_version": "26.7.1",
  "arch": "arm64",
  "hardware_model": "Mac16,10",
  "cpu_count": 10,
  "physical_memory_bytes": 17179869184,
  "uptime_seconds": 42,
  "virtualization": {
    "supported": true,
    "max_vms": 2,
    "active_vms": 0,
    "note": "macOS SLA permits at most 2 additional macOS instances per Mac; see README licensing notes"
  },
  "simulator": {"simctl_available": false},
  "permissions": {
    "accessibility_trusted": false,
    "screen_recording_granted": false,
    "hints": ["Accessibility not granted: System Settings > Privacy & Security > Accessibility > add the macbox-host binary (...)"]
  },
  "workspaces": {"enabled": true, "xcodebuild_available": false, "max_upload_bytes": 67108864, "max_concurrent_builds": 1}
}
```

- `virtualization.supported` is `VZVirtualMachine.isSupported`. It is `false` for an unsigned binary or inside some sandboxes.
- `active_vms` counts sessions in any state that holds a VM slot (see *Session states*), plus image installs that are running.
- `simulator.simctl_available` comes from `xcrun --find simctl` and is cached for 60 s.
- `permissions.hints` is empty when everything is granted.
- `workspaces.xcodebuild_available` comes from `xcrun --find xcodebuild` (cached 60 s). With only the Command Line Tools it is `false`: `xcrun` exits 72 with `unable to find utility "xcodebuild"` (observed on the build machine, 2026-12-10).

---

## Images (base macOS VM bundles)

An image is a directory holding `disk.img` (raw), `aux.img` (VZMacAuxiliaryStorage) and
`hardware-model.bin` (`VZMacHardwareModel.dataRepresentation`).

**ImageRecord**
```json
{
  "id": "img_3f2a…",
  "name": "sequoia-base",
  "bundle_path": "/Users/macbox/Library/Application Support/macbox-host/images/img_3f2a…",
  "status": "ready",
  "created_at": "2026-12-10T10:00:00Z",
  "os_build": "25A354",
  "os_version": "26.0.0",
  "disk_size_bytes": 68719476736,
  "default_cpu_count": 4,
  "default_memory_bytes": 8589934592,
  "error": "only when status=failed",
  "managed": true
}
```

`status` is one of `installing`, `ready`, `failed`. When `managed` is true the bundle lives under the data dir and is deleted together with the image.

### `GET /v1/images`

`200`: `{"images": [ImageRecord, …]}`

### `POST /v1/images`

Registers an existing bundle on disk. Nothing is copied.

Request:
```json
{"name": "base", "path": "/Volumes/vms/base-bundle", "default_cpu_count": 4, "default_memory_bytes": 8589934592}
```
`default_*` are optional and default to 4 CPUs and 8 GiB. `path` must be absolute and contain the three bundle files.

Responses: `201` ImageRecord with `managed: false`, or `400`.

### `POST /v1/images/install`

Starts an **install job**: `VZMacOSRestoreImage` + `VZMacOSInstaller` from a local IPSW. The job holds one VM slot until it finishes.

Request:
```json
{"name": "base-26", "ipsw_path": "/Users/macbox/ipsw/UniversalMac_26.0_Restore.ipsw",
 "disk_size_bytes": 68719476736, "cpu_count": 4, "memory_bytes": 8589934592}
```

- `ipsw_path` must be an absolute path to a local file. The host never downloads anything; use `GET /v1/images/latest-restore-image` to find the URL.
- `disk_size_bytes` defaults to 64 GiB, minimum 32 GiB. The disk is sparse.
- `cpu_count` and `memory_bytes` are raised to the IPSW's minimum if they are below it.

Responses:
- `202`: a JobRecord (below), with `image_id` set. The new image appears with `status: installing`.
- `400` bad path or size.
- `429 vm_limit_exceeded`.
- `503 virtualization_unsupported`.

### `GET /v1/images/latest-restore-image`

`VZMacOSRestoreImage.latestSupported`. This makes a network request from the host to Apple.

`200`:
```json
{"url": "https://updates.cdn-apple.com/…/UniversalMac_…_Restore.ipsw", "build_version": "25A354", "os_version": "26.0.0", "supported_on_host": true}
```

`503 restore_image_unavailable` on failure.

### `GET /v1/images/:id`

`200` ImageRecord, or `404`.

### `DELETE /v1/images/:id`

Responses:
- `204`.
- `409 image_in_use` if any session references the image.
- `409 image_busy` while it is installing.
- `404`.

---

## Jobs

**JobRecord**
```json
{"id": "job_…", "kind": "install_image", "status": "running", "progress": 0.42,
 "image_id": "img_…", "error": "only on failure", "created_at": "…", "updated_at": "…"}
```

Build jobs (`kind: "build"`) also carry `workspace_id`, `phase` (`archive`, `export`, `build`, `collect`, `done`), `exit_code` (of the last xcodebuild run) and, on success, `artifacts` (names).

`status` is one of `queued`, `running`, `succeeded`, `failed`. `progress` runs from 0.0 to 1.0. For installs it is sampled every 2 s from `VZMacOSInstaller.progress`; for builds it steps per phase.

Jobs live in memory only. After a restart they are gone, and any image that was mid-install is marked `failed`. Build logs and the latest successful build's artifacts stay on disk with their workspace.

### `GET /v1/jobs`

`200`: `{"jobs": [JobRecord, …]}`, oldest first.

### `GET /v1/jobs/:id`

`200` JobRecord, or `404`.

### `GET /v1/jobs/:id/log`

Build jobs only. Query: `offset` (byte offset, default 0), `limit` (default 1 MiB, max 8 MiB), `wait_ms` (0-25000).

`200 text/plain; charset=utf-8`: the log bytes from `offset`. With `wait_ms`, the server waits up to that long for new bytes unless the job has finished (a long poll). Headers:
- `X-Macbox-Log-Offset`: the offset of the first byte returned;
- `X-Macbox-Next-Offset`: pass it as the next `offset`;
- `X-Macbox-Log-Size`: current size of the log;
- `X-Macbox-Job-Status`: the job status when the bytes were read. The log is complete once the status is `succeeded` or `failed` and a read returns no bytes.

The log holds xcodebuild's stdout and stderr, plus `[macbox-host]` lines with each command line, the generated exportOptions.plist, exit statuses and artifacts. It is capped at 64 MiB per job. `404` for unknown jobs and install jobs.

### `POST /v1/jobs/:id/cancel`

Cancels a build job: xcodebuild gets SIGTERM, then SIGKILL after 2 s, and the job ends `failed` with `error: "cancelled"`. Returns `200` JobRecord (it may still read `running` for a moment). `409 invalid_state` for install jobs, `404` for unknown ids.

---

## Sessions (per-agent macOS VMs)

Creating a session:
1. Clones the image's `disk.img` and `aux.img` with APFS `clonefile(2)`. This is copy-on-write, nearly instant, and uses no extra space until the guest writes.
2. Generates a new `VZMacMachineIdentifier`.
3. Picks a random locally-administered MAC address.

The VM uses NAT networking (`VZNATNetworkDeviceAttachment`). It has one virtio block disk, a Mac keyboard and trackpad, a virtio-socket device for a future guest agent, and no audio or entropy device. This device set is the one known to work with save/restore.

**SessionRecord**
```json
{
  "id": "ses_9c1e…",
  "name": "agent-1",
  "image_id": "img_3f2a…",
  "bundle_path": "/…/sessions/ses_9c1e…",
  "state": "running",
  "cpu_count": 4,
  "memory_bytes": 8589934592,
  "display": {"width_pixels": 1920, "height_pixels": 1080, "pixels_per_inch": 144},
  "mac_address": "2e:5b:91:0c:7a:13",
  "has_saved_state": false,
  "created_at": "…",
  "updated_at": "…",
  "last_error": "only after a failure"
}
```

### Session states

| state | Holds a VM slot | Notes |
|---|---|---|
| `stopped` | no | Initial state. A cold `start` is allowed. |
| `starting` | yes | Transitional. |
| `running` | yes | |
| `pausing` | yes | Transitional. |
| `paused` | yes | The VM stays in memory. |
| `resuming` | yes | Transitional. |
| `saving` | yes | Transitional. |
| `restoring` | yes | Transitional. |
| `stopping` | yes | Transitional. |
| `error` | no | `last_error` says why. `start` and `restore-state` are allowed. |

Lifecycle calls made while a session is in a transitional state get `409 invalid_state`.

VMs never outlive the daemon. On startup, any session recorded in a slot-holding state is reset to `stopped`, and `last_error` notes the restart.

### `GET /v1/sessions`

`200`: `{"sessions": [SessionRecord, …]}`

### `POST /v1/sessions`

Request:
```json
{"image_id": "img_…", "name": "agent-1", "cpu_count": 4, "memory_bytes": 8589934592,
 "display": {"width_pixels": 1920, "height_pixels": 1080, "pixels_per_inch": 144}}
```
Only `image_id` is required.

Validation:
- `cpu_count` must be between 1 and the host CPU count.
- `memory_bytes` must be between 2 GiB and host RAM.
- `display` width must be 640-6144 px, height 480-3456 px, density 72-300 ppi.

Responses:
- `201` SessionRecord in state `stopped`.
- `400`, or `404` for an unknown image.
- `409 image_not_ready`.
- `503 clone_unsupported` / `disk_full`.

### `GET /v1/sessions/:id`

`200` SessionRecord, or `404`.

### `DELETE /v1/sessions/:id`

Query: `?force=true` powers off a session that is running or paused first.

Deletes the record and the session directory. Only directories inside `<data-dir>/sessions/` are ever removed.

Responses:
- `204`.
- `409 session_active` without `force`.
- `409 invalid_state` while transitional.
- `404`.

### `POST /v1/sessions/:id/start`

Cold boot. Allowed from `stopped` or `error`. If the session has a saved state, it is **discarded**: the disk will diverge from the saved memory image, so restoring it later would corrupt the guest.

Responses:
- `200` SessionRecord in state `running`.
- `409 invalid_state`.
- `429 vm_limit_exceeded`. This also covers Virtualization's own `VZErrorVirtualMachineLimitExceeded`.
- `500`/`503` on a VZ failure; the session goes to `error` with `last_error`.

### `POST /v1/sessions/:id/stop`

Request: `{"force": false}` (optional).
- `force: false` (default) asks the guest to shut down (`requestStop`), waits up to 30 s, then powers off.
- `force: true` powers off immediately.
- A session that is already `stopped` returns `200` unchanged.

Responses: `200` SessionRecord in state `stopped`, or `409 invalid_state`.

### `POST /v1/sessions/:id/pause`

Allowed only from `running`. Responses: `200` with state `paused`, or `409`.

If the guest stops (or the VM fails) while a `start`, `pause`, `resume` or `restore-state` call is in progress, the call fails with `409 vm_stopped`. The session keeps the `stopped` or `error` state that the stop produced, and its VM slot is freed.

### `POST /v1/sessions/:id/resume`

Allowed only from `paused`. Responses: `200` with state `running`, or `409`.

If the session has a saved state (from `save-state` with `stop_after: false`), it is **discarded** before the guest resumes, and `has_saved_state` becomes false. The guest writes to its disk once it runs, so the saved memory image no longer matches the disk, and restoring it would corrupt the guest file system. A `resume` refused with `409` leaves the saved state alone.

### `POST /v1/sessions/:id/save-state`

Saves the VM's memory state to `<session>/state.vzvmsave` using `saveMachineStateTo`. This needs a macOS 14+ host, which is the minimum deployment target. The session must be `paused`.

Request: `{"stop_after": false}` (optional). With `stop_after: true` the VM is powered off after saving, which frees its slot. That makes it a "suspend".

Limits:
- Disk images are **not** part of the saved state. The session's cloned disk on this host is what pairs with it.
- The file is encrypted to this host and user account. It cannot be moved to another Mac.
- The device configuration is checked with `validateSaveRestoreSupport` first.

Responses:
- `200` SessionRecord with `has_saved_state: true`; its state is `paused`, or `stopped` if `stop_after` was set. A later `resume` of the paused session discards the saved state (see `resume`). To keep it, `stop` the paused session instead, or pass `stop_after: true`.
- `409 invalid_state`.
- `422 save_restore_failed`.

### `POST /v1/sessions/:id/restore-state`

Builds a new VM and runs `restoreMachineStateFrom`. The session must be `stopped` or `error`, with a saved state.

Request: `{"resume": true}` (optional; defaults to true). With `resume: false` the session is left `paused`.

On success the saved file is **consumed** (deleted) and `has_saved_state` becomes false, because the disk diverges as soon as the guest runs.

Responses:
- `200` SessionRecord with state `running` (or `paused`).
- `409 no_saved_state` / `invalid_state`.
- `429`.
- `422 save_restore_failed`; the session goes to `error`.

---

## iOS Simulator (`xcrun simctl`)

These routes need **full Xcode** selected (`xcode-select -s /Applications/Xcode.app`). With only the Command Line Tools installed, they return `503 simctl_unavailable`.

Each call has a timeout: 60 s by default, 300 s for boot, shutdown and install. Arguments are passed as an argv array; no shell is ever used.

`:udid` is a device UUID or the literal `booted`. Anything else gets `400`.

**SimDevice**
```json
{"udid": "0F4D8F57-…", "name": "iPhone 16 Pro", "state": "Booted",
 "runtime": "com.apple.CoreSimulator.SimRuntime.iOS-18-2", "os_version": "iOS 18.2",
 "is_available": true, "device_type": "com.apple.CoreSimulator.SimDeviceType.iPhone-16-Pro"}
```

### `GET /v1/simulator/devices`

`200`: `{"devices": [SimDevice, …]}`. The list is sorted by runtime identifier.

### `POST /v1/simulator/devices/:udid/boot`

Idempotent: a device that is already booted returns `200 {"ok": true}`. `502 simctl_failed` on failure.

### `POST /v1/simulator/devices/:udid/shutdown`

Idempotent. Returns `200 {"ok": true}`.

### `POST /v1/simulator/devices/:udid/install`

Request: `{"app_path": "/abs/path/My.app"}`. The path is on the host and must be an absolute path to a simulator-built `.app` bundle.

Returns `200 {"ok": true}`.

### `POST /v1/simulator/devices/:udid/launch`

Request:
```json
{"bundle_id": "com.example.app", "arguments": ["-flag", "1"], "terminate_existing": false}
```

`200`: `{"bundle_id": "com.example.app", "pid": 4242}`. `pid` is left out if simctl did not print one.

### `POST /v1/simulator/devices/:udid/terminate`

Request: `{"bundle_id": "com.example.app"}`. Returns `200 {"ok": true}`.

### `GET /v1/simulator/devices/:udid/screenshot`

`200` `image/png`: the device framebuffer, captured with `simctl io <udid> screenshot --type=png`. It needs no TCC permissions.

---

## UI automation (Accessibility, CGEvent, ScreenCaptureKit)

The binary needs these permissions, granted in System Settings > Privacy & Security:
- **Accessibility**, for tree, query, act, tap, type, key and device-frame.
- **Screen Recording**, for screenshots.

Missing permissions get `403`.

The daemon must run inside a logged-in GUI (Aqua) session; see the README.

### Targets

Every UI request names a `target`:
```json
{"kind": "simulator"}
{"kind": "simulator", "window_title": "iPhone 16 Pro"}
{"kind": "app", "bundle_id": "com.apple.TextEdit"}
{"kind": "app", "pid": 4242}
```

- `simulator` means the running `Simulator.app` (`com.apple.iphonesimulator`).
- `app` needs **exactly one** of `bundle_id` or `pid`.
- `window_title`, a case-insensitive substring, selects a window for screenshot, tap (`window`/`device` space) and device-frame. Otherwise the largest normal on-screen window is used.

A target that is not running gets `404`.

### UiNode (identical to Rust `macbox_core::UiNode`)

```json
{"role": "Button", "label": "OK", "identifier": "ok-button", "value": "1",
 "frame": {"x": 10, "y": 20, "width": 80, "height": 30},
 "enabled": true, "visible": true, "children": [UiNode, …]}
```

| key | rule |
|---|---|
| `role` | `AXRole` with the `AX` prefix stripped: `AXButton` → `Button`, `AXStaticText` → `StaticText`. A missing role becomes `"Unknown"`. |
| `label` | `AXTitle`, falling back to `AXDescription` (iOS-simulator content usually carries its label in `AXDescription`). Left out if both are empty. |
| `identifier` | `AXIdentifier` (the accessibilityIdentifier). Left out if empty. |
| `value` | `AXValue` as a string. Numbers use their decimal form; booleans become `"true"`/`"false"`. Geometry values are dropped. Left out if absent. |
| `frame` | `AXPosition` + `AXSize` in **global screen points, top-left origin**. Always present: `{0,0,0,0}` when unknown. |
| `enabled` | `AXEnabled`, default `true`. Always present. |
| `visible` | `!AXHidden && width > 0 && height > 0`. Always present. |
| `children` | `AXChildren`, in order. Left out when empty. |

### Element refs

A ref has the form `"<pid>:<index path>:<role>[@<fingerprint>]"`, for example `"4242:0.3.1:Button@1c9a07f2"`. The application root is `"4242::Application"`.

The index path is the list of child indexes from the application element, which is the tree's `root`. The fingerprint is 8 lowercase hex digits: a deterministic hash (FNV-1a 32-bit) of the element's subrole together with its `identifier` and `label`, or its rounded size when it has neither. It deliberately leaves out `value` and the frame position, so typing, scrolling and window moves do not stale a ref. `query` always returns fingerprinted refs.

Refs are re-resolved on every use. The server returns `409 stale_ref`, and the client should query again, if any of these holds:
- the path no longer exists;
- the role at that path changed;
- the ref has a fingerprint and the element at that path no longer matches it. For example, a list was reordered or a button was inserted in front of it, so the same index path now holds a different element. A label change (for example Play → Pause) also stales the ref.

A ref without a fingerprint (the 3-part form) is still accepted, for example one the client built from a node's position in a `tree` response. It is checked by role only, so after siblings are reordered it can act on a different element of the same role. Prefer refs from `query`.

### `POST /v1/ui/tree`

Request:
```json
{"target": {"kind": "app", "bundle_id": "com.apple.TextEdit"}, "max_depth": 30, "max_nodes": 2000}
```

- `max_depth` defaults to 30 and is clamped to 0-100. The root is depth 0.
- `max_nodes` defaults to 2000 and is clamped to 1-20000.

`200`:
```json
{"target": {"pid": 4242, "bundle_id": "com.apple.TextEdit", "app_name": "TextEdit"},
 "root": UiNode, "node_count": 187, "truncated": false}
```
`truncated` is true when either limit cut the walk short.

Each AX call to the target app times out after 2 s, so a hung app cannot wedge the daemon.

### `POST /v1/ui/query`

The request needs at least one of `role`, `name` or `identifier`:
```json
{"target": {"kind": "simulator"}, "role": "Button", "name": "Log in", "identifier": null,
 "match": "exact", "enabled_only": false, "visible_only": false, "limit": 50,
 "max_depth": 30, "max_nodes": 2000}
```

- `role` is compared case-insensitively against the normalized role (`Button`) or the raw one (`AXButton`).
- `name` matches `label`, `identifier` or `value`. `match: "exact"` (default) is case-sensitive; `"contains"` ignores case and diacritics.
- `identifier` must match exactly.
- `limit` defaults to 50 and is clamped to 1-1000. Results come in tree pre-order.

`200`:
```json
{"target": {…}, "truncated": false,
 "matches": [{"ref": "4242:0.2.5:Button", "subrole": "AXCloseButton", "node": UiNode /* no children */}]}
```

### `POST /v1/ui/act`

Request:
```json
{"ref": "4242:0.2.5:Button", "action": "press", "fallback_click": true}
```

- `action` is one of `press` (default, `AXPress`), `show_menu`, `raise`, `confirm`, `cancel`, `increment`, `decrement`, `pick`, or `focus` (sets `AXFocused`).
- For `press`: if the element rejects `AXPress` and `fallback_click` is true (the default), the app is brought to the front and its frame center is clicked with CGEvents. The same activation and hit-test checks as `tap` apply.

`200`:
```json
{"performed": "ax_action", "action": "press", "node": UiNode}
```
`performed` is `"ax_action"` or `"click_fallback"`.

Errors: `400` malformed ref or unknown action, `409 stale_ref`, `409 activation_failed` / `point_outside_target` (click fallback only), `422 action_failed`.

### `POST /v1/ui/tap`

Request:
```json
{"target": {"kind": "simulator"}, "x": 120, "y": 300, "space": "device",
 "screen_frame": {"x": 100, "y": 150, "width": 393, "height": 852},
 "device_size": {"width": 393, "height": 852}, "click_count": 1}
```

`space` sets how `x` and `y` are read:
- `screen` (default): global screen points, the same space as `UiNode.frame`. To tap the center of a node from `tree`, pass `frame.x + frame.width/2` and `frame.y + frame.height/2`.
- `window`: relative to the top-left of the target window.
- `device` (simulator only): device points. They are mapped into the on-screen device rect, which comes from:
  1. `screen_frame` if it is given; otherwise
  2. a **heuristic**: the largest AX element inside the Simulator window, which is what `POST /v1/ui/device-frame` returns.

  Scaling is `screen_frame.size / device_size` when `device_size` is given. Otherwise it is **1:1**, which assumes the Simulator window shows one device point per screen point (the "Point Accurate" zoom). This assumption is **unverified**: it was not tested on any Xcode version, because the build host has no Xcode.

`click_count` must be 1-3.

The target app is made frontmost (`AXFrontmost`, falling back to `NSRunningApplication.activate()`). The server then polls the app's `AXFrontmost` for up to 1.5 s and fails with `409 activation_failed` if the app never reports itself frontmost. Next, it checks that the final screen point (in every `space`, including `screen`) is over a visible window of the target app: walking the on-screen windows front to back, a window of the target (at any layer, so its own menus count) passes, while another app's normal window covering the point fails with `409 point_outside_target`. Other apps' higher-layer windows (menu bar, panels, overlays) are not treated as covering. Only then are a mouse move, down and up posted through the HID event tap. **The shared cursor moves.**

`200`:
```json
{"screen_x": 220, "screen_y": 450}
```

### `POST /v1/ui/type`

Request: `{"target": {...}, "text": "hello@example.com"}`. The text must be 1-10000 UTF-16 units.

The target is made frontmost and verified as for `tap` (`409 activation_failed`). The text is then posted as Unicode keyboard events in chunks of ≤ 20 UTF-16 units. Before each chunk the server checks again that the target is still frontmost. If focus moved to another app, typing stops with `409 activation_failed`, and chunks already sent stay sent. Chunks never split a grapheme cluster. The 20-unit chunk size is a conservative choice: the per-event limit of `CGEventKeyboardSetUnicodeString` was not verified here.

For the Simulator, keystrokes reach the iOS device only if the host keyboard is connected (I/O > Keyboard > Connect Hardware Keyboard). Returns `200 {"ok": true}`.

### `POST /v1/ui/key`

Request: `{"target": {...}, "key": "return", "modifiers": ["cmd"]}`.

- `key` is one of `return`, `enter`, `tab`, `space`, `delete`, `forward_delete`, `escape`, `left`, `right`, `up`, `down`, `home`, `end`, `page_up`, `page_down`, `a`, `c`, `v`, `x`, `z`, `h`, `l`, `s`, `w`, `q`. These are US ANSI virtual key codes.
- `modifiers` can include `cmd`, `shift`, `alt`/`option`, `ctrl`/`control` and `fn`.

The target is made frontmost and verified first, as for `tap`. Returns `200 {"ok": true}`, `400` for an unknown key or modifier, or `409 activation_failed`.

### `POST /v1/ui/windows`

Request: `{"target": {...}}`.

`200`:
```json
{"windows": [{"window_id": 812, "pid": 4242, "title": "iPhone 16 Pro", "frame": Rect, "layer": 0, "on_screen": true}]}
```

`title` is left out when it is unknown. Without Screen Recording permission the window server hides other apps' window titles, so the server fills them in from Accessibility instead (`AXTitle` of the app's `AXWindows`, matched by frame), provided Accessibility is granted. With neither permission, titles are usually missing.

`window_title` (on `tap` with `space` `window`/`device`, on `device-frame` and on `screenshot`) uses the same titles. So it works with Accessibility alone. If `window_title` is set, Screen Recording is missing and none of the target's windows has a title even after the Accessibility fill, the call fails with `403 screen_recording_not_granted` rather than a misleading `404`.

### `POST /v1/ui/device-frame`

Request: `{"target": {"kind": "simulator", "window_title": "iPhone"}}`.

`200`: `{"screen_frame": Rect}`, the heuristic device-screen rect in screen points. It can be cached and passed as `screen_frame` to `tap`.

Errors: `422 device_frame_unknown`, `404`.

### `POST /v1/ui/screenshot`

Request: `{"target": {...}}`.

Captures one window with ScreenCaptureKit (`SCScreenshotManager`), at the display's native pixel scale and without the cursor.

`200` `image/png`, with these headers:
- `X-Macbox-Window-Id: 812`
- `X-Macbox-Window-Frame: <x>,<y>,<width>,<height>`, the window's frame in screen points, for mapping pixels back to the `screen` space. The scale is `png_width / frame.width`.

For pixel-exact iOS device images, prefer `GET /v1/simulator/devices/:udid/screenshot`.

---

## Workspaces and builds (`xcodebuild`)

A workspace is a source tree uploaded to the host plus its build outputs. The release flow is: create a workspace, send a manifest, upload the files the host is missing as tar archives, start a build job, follow its log, then download the artifacts.

> **Security:** a build runs the project's build phases, scripts, Swift package plugins and macros as the daemon's user. Anyone with the bearer token can therefore execute code on this Mac. Run the daemon as a dedicated user on a dedicated Mac that holds nothing but the signing identity it needs. See docs/RELEASE.md.

These routes need **full Xcode** for the build itself. Without it a build job fails with `xcodebuild_unavailable` (the other routes still work). xcodebuild has never been run against this code: the machine it was written on has only the Command Line Tools.

**WorkspaceRecord**
```json
{"id": "ws_…", "name": "MyApp", "src_path": "/…/workspaces/ws_…/src", "state": "idle",
 "last_job_id": "job_…", "created_at": "…", "updated_at": "…"}
```
`state` is `idle` or `building`. `src_path` is the host path of the uploaded tree.

On disk (`<data-dir>/workspaces/<ws_id>/`): `src/` (uploads), `DerivedData/` (shared by the workspace's builds, so rebuilds are incremental), `jobs/<job_id>/` (archive, export and zipped apps of the **latest** build only; earlier ones are deleted when a build starts), `logs/<job_id>.log`, `workspace.json` and `artifacts.json`.

### `GET /v1/workspaces`

`200`: `{"workspaces": [WorkspaceRecord, …]}`

### `POST /v1/workspaces`

Request: `{"name": "MyApp"}` (optional, 1-128 printable characters). `201` WorkspaceRecord, or `429 workspace_limit_exceeded`.

### `GET /v1/workspaces/:id`

`200` WorkspaceRecord, or `404`.

### `DELETE /v1/workspaces/:id`

Deletes the workspace directory. `204`, `404`, or `409 build_in_progress`.

### `POST /v1/workspaces/:id/manifest`

Compares the client's file list with `src/` so that only changed files are uploaded.

Request:
```json
{"files": [{"path": "MyApp/AppDelegate.swift", "size": 1234, "sha256": "<64 hex>"}], "delete_stale": true}
```
`200`:
```json
{"missing": ["MyApp/AppDelegate.swift"], "stale": ["Old.swift"], "deleted": 1, "unchanged": 0}
```
- `missing`: paths absent on the host, or whose size or SHA-256 differ. Upload these.
- `stale`: regular files on the host that are not in the manifest. With `delete_stale: true` they are deleted (`deleted` counts them). Directories are left in place.
- Paths follow the upload rules below. A file reached through a symlink on the host counts as missing.
- Host hashes are cached by (size, mtime). The body limit is the upload limit, so large manifests fit.

`400` for bad paths, hashes or duplicates; `409 build_in_progress`.

### `PUT /v1/workspaces/:id/files`

Body: a **plain tar** archive, `Content-Type: application/x-tar`, at most `--max-upload-bytes` (default 64 MiB). Larger trees are sent as several archives; each one is merged into `src/`. Compressed archives (tar.zst or tar.gz) are not accepted. The daemon has no third-party dependencies, and the macOS `bsdtar` on the build machine (`bsdtar 3.5.3 - libarchive 3.7.4 zlib liblzma bz2lib`) has no zstd support.

`200`: `{"files_written": 12, "directories_created": 3, "bytes_written": 48213}`.

**Upload rules.** The whole archive is validated before anything is written:
- regular files and directories only, in POSIX ustar, pax (`path` records) or GNU long-name (`L`) form;
- symlinks, hard links, devices and FIFOs get `400 invalid_archive` (the Rust client dereferences symlinks that stay inside the project);
- absolute paths, `..` components, NUL bytes and backslashes are rejected, and so are header checksum errors, truncation, more than 200 000 entries or more than 8 GiB of content;
- the permission bits are reduced to `0644`, or `0755` if any execute bit was set.

While writing, every parent directory is checked with `lstat` and must be a real directory, never a symlink. Each file is written to a temp name with `O_NOFOLLOW|O_EXCL` and then renamed into place.

`400 invalid_archive`, `409 build_in_progress`, `413`, `415` for any other content type, `503 disk_full`.

### `POST /v1/workspaces/:id/build`

Starts a build job and returns `202` JobRecord at once. Follow it with `GET /v1/jobs/:id` and `GET /v1/jobs/:id/log`.

Request (only `scheme` and one of `project`/`workspace` are required):
```json
{"action": "archive", "project": "MyApp.xcodeproj", "scheme": "MyApp", "configuration": "Release",
 "platform": "ios", "export_method": "app-store", "team_id": "ABCDE12345", "signing_style": "automatic",
 "allow_provisioning_updates": true,
 "authentication_key": {"path": "/Users/macbox/keys/AuthKey_ABC123.p8", "key_id": "ABC123", "issuer_id": "…"},
 "provisioning_profiles": {"com.example.app": "MyApp AppStore"},
 "build_settings": {"MARKETING_VERSION": "1.2.0", "CURRENT_PROJECT_VERSION": "42"},
 "upload_symbols": true, "timeout_seconds": 3600}
```

The host builds argv lists from these fields; clients cannot pass raw xcodebuild arguments. Values must not start with `-` or contain control characters. `project`/`workspace` must be a real directory inside `src/`. `build_settings` names must match `[A-Z_][A-Z0-9_]*`, at most 64 of them. `team_id` must be 10 upper-case letters or digits. `authentication_key.path` must be an absolute path to an existing `.p8` **on the host**; keys are never uploaded.

`action: "archive"` (default) runs:
```
xcrun xcodebuild (-project P | -workspace W) -scheme S -configuration C -destination generic/platform=iOS|macOS
      -derivedDataPath <ws>/DerivedData -archivePath <job>/App.xcarchive [-allowProvisioningUpdates]
      [-authenticationKeyPath … -authenticationKeyID … -authenticationKeyIssuerID …]
      [DEVELOPMENT_TEAM=T] [CODE_SIGN_STYLE=Automatic|Manual] [KEY=VALUE …] archive
xcrun xcodebuild -exportArchive -archivePath <job>/App.xcarchive -exportPath <job>/export
      -exportOptionsPlist <job>/ExportOptions.plist [-allowProvisioningUpdates] [auth key flags]
```
The generated `ExportOptions.plist` has `method`, `destination: export`, and `teamID`, `signingStyle`, `uploadSymbols` and `provisioningProfiles` when those are given. `export_method` accepts `app-store`, `ad-hoc`, `development`, `enterprise`, `developer-id`, `mac-application`, `validation`, `package`, and the newer names `app-store-connect`, `release-testing`, `debugging`. The default is `app-store`, or `mac-application` for macOS. The plist gets the newer name on Xcode 15.3 or later and the older one before that, depending on the version `xcodebuild -version` reports. The rename comes from Apple forum posts and third-party tooling and was not checked against an installed Xcode.

`action: "build"` runs `xcodebuild … -destination 'generic/platform=iOS Simulator' … build` (or `generic/platform=iOS` with `"simulator": false`, or macOS). Its `.app` products in `DerivedData/Build/Products/<Configuration>-iphonesimulator` become artifacts. Before the build starts, that one Products directory is deleted. An earlier build's `.app` (another scheme, or a renamed target) is therefore never reported as an artifact of this job. Intermediates and other configurations' products are kept, so builds stay incremental. `app_path` points into DerivedData, so the next build of the workspace replaces it. The artifact's `app_path` can then be passed to `POST /v1/simulator/devices/:udid/install`.

The job first runs `xcrun xcodebuild -version` and fails with `xcodebuild_unavailable` if that fails. A failing xcodebuild ends the job with `error: "build_failed: …"`. `timeout_seconds` (60-14400, default 3600) covers the whole job.

Responses: `202` JobRecord; `400`; `404`; `409 build_in_progress`; `429 build_limit_exceeded`.

### `GET /v1/workspaces/:id/artifacts`

The artifacts of the workspace's latest **successful** build.

**ArtifactRecord**
```json
{"name": "MyApp.ipa", "size_bytes": 5242880, "kind": "ipa", "sha256": "<64 hex>", "job_id": "job_…",
 "host_path": "/…/jobs/job_…/export/MyApp.ipa"}
```
`kind` is `ipa`, `pkg`, `dmg` or `zip` for files found in the export directory (or the products directory for `build`). It is `app_zip` for an `.app` directory that the host zipped with `/usr/bin/ditto -c -k --keepParent`; those records also carry `app_path`, the unzipped bundle on the host.

`200`: `{"artifacts": [ArtifactRecord, …]}`

### `GET /v1/workspaces/:id/artifacts/:name`

Downloads one artifact in pieces. Query: `offset` (default 0) and `length` (default 16 MiB, max 64 MiB). `200 application/octet-stream` with:
- `X-Macbox-Offset`;
- `X-Macbox-Total-Size`;
- `X-Macbox-Sha256`, the hash of the whole file, so the client can verify what it reassembled.

`:name` must be a single file name (letters, digits, space, `.`, `_`, `-`). Responses: `404` for unknown names, `400` for an offset past the end.

---

## Versioning

Breaking changes will be made under `/v2`. Within `v1` the server may add response fields and new error codes, so clients should ignore unknown fields.
