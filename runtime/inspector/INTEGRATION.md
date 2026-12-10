# macbox inspector: UI tree and actions for AppKit apps under Darling

`libmacbox_inspector.dylib` is an Objective-C dylib. It is built on Linux with
`runtime/scripts/mac-cc` and injected into a Mac app running under Darling with
`DYLD_INSERT_LIBRARIES`. Inside the app it serves the app's view tree as JSON in the shape of
`macbox_core::UiNode`, with frames in X11 root-window pixels (the same space as `xdotool` and the
Darling backend's `tap`). It also offers `press`, `set_value` and `focus` actions, which do not
depend on synthetic pointer input.

This file is the contract that `crates/macbox-darling` can implement `ui_tree` against.

Status (2026-12-10): everything below was verified in an E2B sandbox from the `macbox-darling`
template (Darling v0.1.20260608 debs, Ubuntu 24.04, clang-18). `tests/e2e.sh` checks each claim,
and its output is in `evidence/` (see "Evidence" at the end).

## Files

| File | Purpose |
|---|---|
| `src/macbox_inspector.m` | The dylib. It links Foundation and libobjc only. AppKit classes are looked up with `NSClassFromString`. |
| `src/inspector_decls.h` | Declarations the clean-room SDK lacks: sockets, `dlsym`, and a few AppKit methods that Darling exports. |
| `build.sh` | `runtime/inspector/build.sh [out-dir]` builds `<out-dir>/libmacbox_inspector.dylib` (default `runtime/inspector/build/`). |
| `macbox_inspect.py` | Reference client and CLI (Python 3 stdlib): `ping`, `tree`, `outline`, `find`, `center`, `press`, `set-value`, `focus`, `wait`. It is not called `inspect.py` because a script with that name shadows the stdlib `inspect` module, and on Python 3.14 `argparse` then fails at import. |
| `tests/launch-injected.sh` | Launches an app under Darling with the dylib injected, then waits for `ping`. |
| `tests/e2e.sh` | The end-to-end test that produced `evidence/`. |
| `tests/NotesApp.m` | A copy of `examples/darling-notes/NotesApp.m`, unmodified. |

## 1. Build

```sh
runtime/inspector/build.sh /some/dir      # -> /some/dir/libmacbox_inspector.dylib (62 KB, about 1 s)
```

This is `mac-cc -O2 -fobjc-arc -dynamiclib -framework Foundation`. Like every `mac-cc` link, the
result carries the `__TEXT,__macbox_test` test-build marker. The dylib is a test and automation
tool, never part of a shipped app.

The dylib links only `/usr/lib/libobjc.A.dylib`, Foundation, CoreFoundation and libSystem
(`llvm-objdump --macho --dylibs-used`). When it is injected into a process without AppKit, AppKit
is not loaded.

## 2. Injection: environment variables

All paths that the *app* reads are **Darling-side paths**: a Linux path `P` is seen inside Darling
as `/Volumes/SystemRoot` + `P`.

| Variable | Required | Meaning |
|---|---|---|
| `DYLD_INSERT_LIBRARIES` | yes | Darling-side path of the dylib, e.g. `/Volumes/SystemRoot/opt/macbox/lib/libmacbox_inspector.dylib`. |
| `MACBOX_INSPECTOR_SOCKET` | one of the two | Darling-side path of the unix socket to create, e.g. `/Volumes/SystemRoot/tmp/macbox-<session>.sock`. At most 103 bytes, and the `/Volumes/SystemRoot` prefix uses 19 of them. The host connects to the **Linux** path (`/tmp/macbox-<session>.sock`). |
| `MACBOX_INSPECTOR_TCP_PORT` | one of the two | Also, or instead, listen on `127.0.0.1:<port>`. This was verified from the Linux side: Darling shares the host network namespace. |
| `MACBOX_INSPECTOR_TARGET` | no | Basename or full path of the main executable that should serve. Default: any process that has AppKit loaded (`NSClassFromString(@"NSApplication") != nil` in the constructor). |
| `MACBOX_INSPECTOR_TIMEOUT` | no | Seconds to wait for the main thread per request. Default `5`. |
| `MACBOX_INSPECTOR_VERBOSE` | no | `1` logs gating, accepts and reads to stderr. |
| `MACBOX_INSPECTOR_INHERIT` | no | `1` keeps the variables in the serving process's environment. By default they are removed, so the app's own child processes do not inject. |

**Where to set them: on the Linux side of `darling shell`**, in the same environment as `DISPLAY`.
`tests/e2e.sh` step 6 verifies that this reaches the app. The backend's current launch shape,
`darling shell /bin/sh -c 'echo MACBOX_PID_<token>=$$; exec "$0" "$@"' <exe>`, works unchanged.

Every process that Darling starts for that command inherits the variables, so the dylib is also
loaded into `/bin/bash` and `/usr/libexec/path_helper`. Those processes do not have AppKit, so
the constructor leaves them alone and passes the environment on unchanged. The serving process
is the app (`evidence/appkit-events.txt`, run with `MACBOX_INSPECTOR_VERBOSE=1`):

```
macbox-inspector[51]: not the target (/bin/bash); passing the environment on
macbox-inspector[53]: not the target (/usr/libexec/path_helper); passing the environment on
macbox-inspector: listening on /Volumes/SystemRoot/tmp/mbi-e2e.t6kyzf/appkit.sock (pid 51)
```

The serving process always prints one line to stderr:
`macbox-inspector: listening on <socket> (pid <darling pid>)`. The socket file appearing on the
Linux side is a readiness signal, but `ping` is the reliable one.

Exporting the variables inside Darling's shell also works (`tests/launch-injected.sh`):
`darling shell /bin/sh -c 'export DYLD_INSERT_LIBRARIES=… MACBOX_INSPECTOR_SOCKET=…; exec "$@"' sh <exe>`.

### Why `DYLD_INSERT_LIBRARIES` works under Darling (source)

Darling v0.1.20260608 pins `src/external/dyld` to darlinghq/darling-dyld
`63f667cf06d7ed59553adebb0c8d70a117135ac9`. In `src/dyld2.cpp` at that commit:

- Lines 2140-2141 parse `DYLD_INSERT_LIBRARIES` into `sEnv.DYLD_INSERT_LIBRARIES`.
- Lines 7244-7246 call `loadInsertedDylib()` for each entry.
- On macOS, restricted processes lose `DYLD_*` variables. Lines 5338-5385 restrict a process
  when `amfi_check_dyld_policy_self()` says so, and line 6725 then prunes the environment.
  Lines 103-105 are Darling's stub:
  `#ifdef DARLING int amfi_check_dyld_policy_self(...) { *output_flags = 0x3F; return 0; }`.
  `0x3F` grants every `AMFI_DYLD_OUTPUT_ALLOW_*` bit, including path variables and
  failed-insertion tolerance. So Darling never restricts a process. A setuid `darling` launcher
  or a code signature does not matter.
- Because `ALLOW_FAILED_LIBRARY_INSERTION` is set, a wrong dylib path does **not** stop the app.
  dyld prints
  `dyld: warning: could not load inserted library '<path>' into hardened process because image not found`
  and the app runs without the inspector (observed in E2B). In that case the backend sees no
  socket and should time out with that message in mind.

## 3. Protocol

The transport is a unix stream socket or loopback TCP. The framing is **one JSON object per line
in each direction** (UTF-8, `\n`-terminated). A connection may carry many requests, which are
answered in order. Connections are served one at a time. Every request is a flat object.

| Request | Meaning |
|---|---|
| `{"id":1,"cmd":"ping"}` | Answered on the socket thread without touching the main thread. Returns `pid` (Darling pid), `process`, `app` (whether `NSApp` exists yet) and `version` (`"1"`). |
| `{"id":2,"cmd":"tree"}` | Returns `tree`, the full UiNode tree, and `count`, the number of nodes. |
| `{"id":3,"cmd":"press", <target>}` | Calls `-[NSControl performClick:]` on the target. This is the button's real target/action path, with no pointer events. Refused for a non-NSControl or a disabled control. |
| `{"id":4,"cmd":"set_value", <target>, "text":"hi", "commit":true}` | `-setStringValue:` on an NSControl. `"commit":true` also sends the control's action (like pressing Return). |
| `{"id":5,"cmd":"focus", <target>}` | `makeKeyAndOrderFront:` on its window, then `makeFirstResponder:`. |

`<target>` is one of these:
- `"path":"0/0/3"`, the `path` of a node from the last `tree`. This is exact, but it changes if
  views are added or removed.
- `"identifier":"…"`, `"label":"…"` or `"value":"…"`. The first depth-first match wins, checked
  in that order of keys. You can add `"role":"Button"` to narrow the match. Label matching uses
  the same rules as the tree (button title, static text, text field placeholder, then
  `accessibilityLabel` and tooltip).

Every response has `id` (echoed: a string stays a string, a number stays a number), `ok`
(boolean), and either the payload or `"error": "<message>"`. Main-thread requests also have `ms`,
the time in the app from enqueue to done. Action responses include
`"element": {"role": …, "frame": …}`.

```
→ {"id":7,"cmd":"press","label":"Add note","role":"Button"}
← {"id":7,"ok":true,"ms":6.5,"element":{"role":"Button","frame":{"x":452,"y":380,"width":80,"height":32}}}
→ {"id":8,"cmd":"press","label":"No such button"}
← {"id":8,"ok":false,"ms":2.9,"error":"no element with label == \"No such button\""}
```

Errors observed in the test are in `evidence/notes-errors.json`: unknown label, a press on a
non-control view, an unknown `cmd`, and bad JSON. If the main thread does not answer within
`MACBOX_INSPECTOR_TIMEOUT`, the answer is `ok:false` with
`"main thread did not answer within 5.0 s (is the app's run loop running?)"`. The connection
stays usable.

**Main-thread hop.** The socket thread calls
`-performSelectorOnMainThread:withObject:waitUntilDone:NO modes:` with
`kCFRunLoopCommonModes`, `kCFRunLoopDefaultMode`, `NSModalPanelRunLoopMode` and
`NSEventTrackingRunLoopMode`, then polls a completion flag. Darling's Foundation exports this
method (`llvm-nm`). The job object owns its request and buffers (ARC), so a timed-out request
that runs later is harmless.

## 4. Tree schema

Every node deserializes as `macbox_core::UiNode`: `role`, `label?`, `identifier?`, `value?`,
`frame{x,y,width,height}`, `enabled`, `visible` and `children`. serde ignores the extra fields
listed below because `UiNode` does not use `deny_unknown_fields`. This was checked with a scratch
binary that depends on this repo's `crates/macbox-core`. It parsed the E2B `notes-tree-0.json` and
`appkit-tree.json` with `serde_json::from_value::<UiNode>`, and `UiNode::find("Add note")`
returned frame `{452,380,80,32}`, centre `(492,396)`. `find("Click me")` returned `{240,574,140,36}`.

```
Application  label=<process name>, frame=primary screen (0,0,1280,800), extra: pid
└─ Window    label=title, frame=window frame incl. title bar, extra: class, path "<i>", window_number, key
   └─ <contentView>  (path "<i>/0")
      └─ … subviews in -subviews order, path "<i>/0/<k>/…"
```

**Coordinates.** Frames are X11 root pixels with a top-left origin, the same space as
`xdotool mousemove` and `Backend::tap`. They are computed as follows:
`-[NSView convertRect:bounds toView:nil]` gives window coordinates. Darling's Cocotron converts to
the window's `_backgroundView`, which covers the whole frame (`AppKit/NSView.m:1000-1020` at
darling-cocotron `c8d38d16`). Adding `window.frame.origin` gives Cocoa screen coordinates. The y
axis is then flipped with the primary screen height. With no window manager, a Darling X11 window
is exactly the `NSWindow` frame. The test asserts equality with `xdotool getwindowgeometry`
(`560x442+80+278` for NotesApp), and `Add note` comes out at exactly window origin + the app's
layout numbers. So `Rect::center()` of a node can be passed straight to `tap`.

**Roles.** The most specific match wins.

| Class (or subclass) | role | label | value |
|---|---|---|---|
| NSWindow | `Window` | title | |
| NSSecureTextField | `SecureTextField` | placeholder | `•••` if non-empty |
| NSTextField, editable | `TextField` | `placeholderString` | `stringValue` |
| NSTextField, not editable | `StaticText` | `stringValue` | `stringValue` |
| NSPopUpButton / NSButton | `PopUpButton` / `Button` | title | `state` (`"0"`/`"1"`) |
| NSComboBox, NSSearchField, NSSlider, NSStepper, NSSegmentedControl | `ComboBox`, `SearchField`, `Slider`, `Stepper`, `SegmentedControl` | | `stringValue` |
| NSImageView, NSProgressIndicator, NSTextView, NSTableView, NSOutlineView, NSScrollView, NSTabView, NSBox | `Image`, `ProgressIndicator`, `TextArea`, `Table`, `Outline`, `ScrollArea`, `TabGroup`, `Group` | | |
| anything else | the class name (`NSView`, `Banner`, …) | | |

When the app implements `accessibilityLabel`, it overrides the label. Otherwise the label falls
back to `accessibilityTitle`, then `toolTip`. The identifier is `accessibilityIdentifier`, then
`-[NSView identifier]`; AppKit's auto-generated `_NS:` identifiers are dropped. `enabled` is
`-[NSControl isEnabled]`, and is true for non-controls. A node is `visible` when its window is
visible, the view is not hidden (`isHiddenOrHasHiddenAncestor`), and its frame is non-empty.
Extra fields on every view node are `class` (the Objective-C class name) and `path` (the action
target).

### NSAccessibility in Darling's AppKit: not usable

The tree is built from the view hierarchy, not NSAccessibility, because Darling's AppKit
(Cocotron) does not implement NSAccessibility on views:

- At darling-cocotron `c8d38d16` (the commit pinned by Darling v0.1.20260608):
  - `AppKit/NSView.m` and `AppKit/NSControl.m` contain no `accessibility` symbol at all.
  - `AppKit/NSWindow.m:210` only `@synthesize`s `accessibilityElement`.
  - `AppKit/NSAccessibility.m` defines only the `NSAccessibility*Attribute`/`Role`/`Notification`
    string constants.
- `llvm-nm` of the shipped `AppKit.framework/Versions/C/AppKit` has 364 symbols matching
  `accessib`. Nearly all are those constants. The only methods are
  `-[NSWindow isAccessibilityElement]`/`setAccessibilityElement:`, and `forwardInvocation:` /
  `methodSignatureForSelector:` stubs on `NSAccessibilityElement`,
  `NSAccessibilityCustomChooser…` and `NSAccessibilityRemoteUIElement`. There is no
  `accessibilityChildren`, `accessibilityLabel` or `accessibilityFrame` on NSView or NSControl.

The inspector still calls `accessibilityLabel`, `accessibilityIdentifier`, `accessibilityTitle`
when a view responds to them. That covers apps that implement them on their own classes.

## 5. Wiring into `crates/macbox-darling` (suggested)

This section was written against `crates/macbox-darling` at commit `9a17455`, which added
in-process X input and capture, `windows`, `wait_for_window`, `screenshot_window` and
`capture_frame`. That API needs no change to carry the inspector.

1. **Ship the dylib.** Build it once with `runtime/inspector/build.sh <dir>` (template build time
   or first boot). Add a `DarlingConfig::inspector_dylib: Option<PathBuf>` that holds a Linux
   path, so `None` keeps today's behaviour.
2. **Launch.** Both launch paths already append `DarlingConfig::app_env` to the
   `darling shell` env: `launch()` at `backend.rs:792`, and detached sessions in `s_launch` at
   `backend.rs:1488`. Pushing the variables there, or into the per-launch `env` next to it, is all
   the injection needs:
   - `DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot<dylib>`
   - `MACBOX_INSPECTOR_SOCKET=/Volumes/SystemRoot<state_dir or /tmp>/inspector-<token>.sock`.
     Use a per-launch socket, because `app_env` is shared by every launch.
   - `MACBOX_INSPECTOR_TARGET=<exe basename>`. This is optional, but makes the choice explicit.

   They reach Darling's `/bin/bash` and the `/bin/sh -c 'echo MACBOX_PID_…; exec "$0"'` wrapper
   too. Gating makes those pass the variables on, as tested. Remember the Linux socket path in the
   session (`state.json` for detached sessions).
3. **Readiness.** After `wait_for_window`, retry `ping` for up to ~10 s. The listener comes up in
   the dylib constructor, before `main`, so it is normally ready before the window.
4. **`ui_tree`.** Today `ui_tree` returns `Unsupported` (`backend.rs:994`). Instead, send
   `{"id":N,"cmd":"tree"}`, read one line, and deserialize `tree` as `UiNode`. If there is no
   socket or no answer, keep the `Unsupported` text and add the reason. `tap_element` in
   `macbox-cli` already taps `frame.center()`, which is in the same root-window pixels as `tap`
   and the in-process XTEST path, so it works unchanged. As a cheap sanity check, each `Window`
   node's frame should equal the `WindowInfo.rect` of the X window returned by `windows()`.
   In E2B the frame equalled `xdotool getwindowgeometry` exactly, and `windows()` reads the same
   X geometry; this comparison itself was not run.
5. **Optional actions.** Add a `press`/`set_value` fast path (by label, identifier or path) for
   agents. On Darling it sidesteps the AppKit first-responder bug described in
   `docs/DARLING.md` ("a text field stops taking input after its action clears it"): with pixel
   input only the first NotesApp note is added, but `set_value` + `press` added three notes in a
   row (`evidence/notes-app-events.txt`).

```rust
// Cargo deps already in the workspace: tokio (net, io-util, time), serde_json, macbox-core.
use macbox_core::UiNode;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

async fn inspector_call(sock: &std::path::Path, req: serde_json::Value) -> std::io::Result<serde_json::Value> {
    let mut s = UnixStream::connect(sock).await?;
    let mut line = serde_json::to_vec(&req)?;
    line.push(b'\n');
    s.write_all(&line).await?;
    let mut resp = String::new();
    BufReader::new(s).read_line(&mut resp).await?;
    Ok(serde_json::from_str(&resp)?)
}

async fn ui_tree(sock: &std::path::Path) -> Result<UiNode, String> {
    let fut = inspector_call(sock, serde_json::json!({"id": 1, "cmd": "tree"}));
    let r = tokio::time::timeout(std::time::Duration::from_secs(10), fut)
        .await.map_err(|_| "inspector timed out".to_string())?
        .map_err(|e| format!("inspector socket {}: {e}", sock.display()))?;
    if r["ok"] != true {
        return Err(r["error"].as_str().unwrap_or("inspector error").to_string());
    }
    serde_json::from_value(r["tree"].clone()).map_err(|e| e.to_string())
}

// press: inspector_call(sock, json!({"id": 2, "cmd": "press", "label": "Add note", "role": "Button"}))
```

## 6. Limits

- **AppKit views only.** The tree covers `NSApp.windows` → `contentView` → `subviews`. Menus are
  not included: there is no menu bar without a window manager. Cocotron draws table and outline
  rows, so they appear as a single `Table`/`Outline` node with no row children. UIKit and SwiftUI
  apps on Darling are not covered.
- **Primary screen only.** The y flip uses `[NSScreen screens][0]`. Xvfb has one screen.
- `press` uses `performClick:`, which runs the control's target/action. Code that only reacts to
  `mouseDown:` in a custom view needs a pixel tap at the node's centre.
- Requests are served one connection at a time. A slow client delays others, but does not
  block the app.
- **Darling quirk found here.** `accept(fd, NULL, NULL)` **kills the process** under Darling. In a
  negative-control build (`-DMBI_TEST_NULL_ACCEPT`), the app died at the first connection. The
  client got `ECONNRESET`, and later connects were refused (`tests/e2e.sh` step 7). The dylib
  always passes an address buffer.
- **Unexplained hang after a Darling process crash.** In two runs where the timing step ran
  *after* the negative control crashed a second NotesApp, the `tree` requests to the first,
  healthy NotesApp hung. The E2B command then hit its 600 s limit with `timing.txt` empty. The
  cause was not investigated: it may be Darling-wide (darlingserver after a crash). `e2e.sh` now
  runs the negative control last. A backend should put a timeout on every inspector call, as
  the Rust snippet does.

## Evidence (`evidence/`, from `tests/e2e.sh`)

`e2e-run.log` is the full PASS/FAIL transcript: 15 checks, 0 failures, on template
`macbox-darling` (2 vCPU / 4 GB). An earlier version of the script, which lacked the gating and
negative-control checks, also passed all 13 of its checks on `macbox-darling-6g` (4 vCPU / 6 GB).

| File | Contents |
|---|---|
| `notes-tree-0.json`, `notes-outline-0.txt` | NotesApp tree at launch: `Button "Add note" [452,380 80x32]`. |
| `notes-xwindow.txt` | `xdotool` geometry of the same window (`560x442+80+278`). |
| `notes-pixel-targets.txt` | Centres used for the xdotool clicks (TextField `270,396`, Add note `492,396`). |
| `notes-app-events.txt` | The app's own stdout: `ADD typed via xdotool`, then `ADD inspector note 1..3`. |
| `notes-actions.jsonl` | `set_value`/`press` responses. |
| `notes-tree-final.json`, `notes-outline-final.txt` | Tree at the end: `Notes: 4` and the four list lines. |
| `notes-errors.json` | The error responses. |
| `appkit-*.json/txt`, `appkit-window.log` | `runtime/tests/darwin-bins/appkit_window` injected via Linux-side env: tree, press, then a pixel click (3 `button clicked` lines). The process-gating log lines are also here. |
| `negative-null-accept.log` | The `accept(fd, NULL, NULL)` negative control: it was listening, no answer came, and no process was left. |
| `notes-1-launched.png`, `notes-2-after-pixel-click.png`, `notes-3-after-press-actions.png`, `appkit-window.png` | Screenshots. |
| `timing.txt` | `tree` round trip over the unix socket. Over 20 runs: min 3.9 ms, median 4.6 ms, max 22.4 ms for 10 nodes. The app's main thread spent 2.6 ms. |
