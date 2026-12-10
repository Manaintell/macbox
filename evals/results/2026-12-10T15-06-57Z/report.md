# macbox eval report

- Commit: `9c788ba4736912dfffb17b5da93563867cc51407` (tested from `git archive`; uncommitted changes are not included)
- Template: `macbox-darling-6g`, started 2026-12-10T15:06:58.035Z, wall time 7.5 min
- Setup (upload + rustup + `cargo build -p macbox-cli`): ok, {"upload_source":5300,"rustup":14873,"cargo_build_macbox_cli":57882}
- **Pass rate: 5/6 scored scenarios** (pass / (pass + fail)); known_issue 1, skipped 0. Assertions: 128/134 passed (2 failing as known issues).

| Scenario | Status | Attempts | Assertions | Key values | Time |
|---|---|---|---|---|---|
| mcp-contract | **pass** | 1 | 24/24 | tools: 19 | 2 s |
| toolchain | **pass** | 1 | 3/3 | pass=9 fail=0 skip=0 | 12 s |
| darling-mac-notes | **known_issue** | 1 | 16/18 | ADD lines: ["Buy milk"] | 20 s |
| electron-todo | **pass** | 1 | 35/35 | Items: 3; mac .app exe: Mach-O 64-bit arm64 | 163 s |
| electron-observe-act | **pass** | 1 | 22/22 | act: Items: 1; since: unchanged | 5 s |
| publish-dry-run | **fail** | 2 | 12/16 | exit 1; null; Assets.car yes | 16 s |
| uikit-tap | **pass** | 1 | 16/16 | TAP1 yes, TAP2 yes | 149 s |

## mcp-contract: pass

macbox mcp (darling backend): tools/list matches the committed #[tool] set; unsupported op, invalid args, unknown tool -> isError/JSON-RPC error with hint; server keeps answering.

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| MCP session ran and produced a transcript | pass | transcript | transcript |
| initialize returns serverInfo.name "macbox" | pass | macbox | macbox |
| initialize advertises the tools capability | pass | capabilities.tools | {"tools":{}} |
| tools/list contains every #[tool] in server.rs at the pinned commit | pass | ["build","doctor","boot","status","shutdown","install","launch","terminate","screenshot","ui_tree","logs","tap","tap_element","swipe","type_text","press_button","observe","act","wait_for"] | {"names":["act","boot","build","doctor","install","launch","logs","observe","press_button","screenshot","shutdown","status","swipe","tap","tap_element","terminate","type_text","ui_tree","wait_for"],"missing":[]} |
| tools/list has no tools beyond server.rs | pass | [] | [] |
| tool count equals #[tool] count (19) | pass | 19 | 19 |
| every tool has a description (>= 20 chars) | pass | [] | [] |
| every tool has an object inputSchema | pass | [] | [] |
| tap schema requires x and y | pass | ["x","y"] | ["x","y"] |
| unsupported: tools/call result has isError=true (not a JSON-RPC failure or crash) | pass | true | {"is_error":true,"transport_error":null} |
| unsupported: message carries a "Hint:" line | pass | Hint: ... | ui_tree failed: unsupported by backend 'darling': ui_tree: no accessibility bridge from Darling's AppKit to the host is known (no AT-SPI export, and macOS AX APIs are not wired up); use screenshot + tap by pixel Hint: th |
| unsupported: message mentions unsupported|cannot|not support | pass | unsupported\|cannot\|not support | ui_tree failed: unsupported by backend 'darling': ui_tree: no accessibility bridge from Darling's AppKit to the host is known (no AT-SPI export, and macOS AX APIs are not wired up); use screenshot + tap by pixel Hint: th |
| bad_coord: tools/call result has isError=true (not a JSON-RPC failure or crash) | pass | true | {"is_error":true,"transport_error":null} |
| bad_coord: message carries a "Hint:" line | pass | Hint: ... | tap failed: configuration error: x must be a finite, non-negative number of device points (got -5) Hint: check the arguments and macbox.toml (`doctor` prints the effective setup). |
| bad_coord: message mentions x | pass | x | tap failed: configuration error: x must be a finite, non-negative number of device points (got -5) Hint: check the arguments and macbox.toml (`doctor` prints the effective setup). |
| missing_path: tools/call result has isError=true (not a JSON-RPC failure or crash) | pass | true | {"is_error":true,"transport_error":null} |
| missing_path: message carries a "Hint:" line | pass | Hint: ... | install failed: not found: /nonexistent/Nope.app does not exist Hint: check that the path / bundle id / element exists (paths are on the machine running macbox). |
| missing_path: message mentions does not exist | pass | does not exist | install failed: not found: /nonexistent/Nope.app does not exist Hint: check that the path / bundle id / element exists (paths are on the machine running macbox). |
| empty_bundle: tools/call result has isError=true (not a JSON-RPC failure or crash) | pass | true | {"is_error":true,"transport_error":null} |
| empty_bundle: message carries a "Hint:" line | pass | Hint: ... | launch failed: configuration error: `bundle_id` must not be empty Hint: check the arguments and macbox.toml (`doctor` prints the effective setup). |
| empty_bundle: message mentions bundle_id | pass | bundle_id | launch failed: configuration error: `bundle_id` must not be empty Hint: check the arguments and macbox.toml (`doctor` prints the effective setup). |
| unknown tool: JSON-RPC error response (server did not crash) | pass | error object | {"jsonrpc":"2.0","id":7,"error":{"code":-32602,"message":"tool not found"}} |
| status still answers after the error cases | pass | non-error text | {"error":null,"is_error":false,"text":"{\n  \"backend\": \"darling\",\n  \"platform\": \"macos\",\n  \"ready\": false,\n  \"detail\": \"not booted; prefix /home/user/.darling; session /tmp/eval-mcp-contract-state\"\n}"} |
| server exits 0 when stdin closes | pass | 0 | 0 |

Timings (ms): {"total":2389,"mcp_session_contract":544,"tools_list_ms":2}

Sandbox memory used: 413 MB; top RSS: mldr 71 MB, darlingserver 26 MB, envd 24 MB, mldr 24 MB, mldr 13 MB, systemd 12 MB, mldr 12 MB, mldr 10 MB

## toolchain: pass

runtime/tests/darwin-bins/run_tests.sh: mac-cc builds C/ObjC/AppKit test programs on Linux, they run under Darling, 9/9 checks pass.

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| run_tests.sh exit status 0 | pass | 0 | 0 |
| 9 of 9 checks pass | pass | pass=9 fail=0 | pass=9 fail=0 skip=0 |
| no skipped checks | pass | 0 | 0 |

Timings (ms): {"total":11993,"run_tests":10678}

Sandbox memory used: 419 MB; top RSS: mldr 71 MB, darlingserver 27 MB, mldr 24 MB, envd 24 MB, mldr 13 MB, systemd 12 MB, mldr 12 MB, mldr 10 MB

Notes:
- summary: PASS toolchain:build_version; PASS toolchain:marker_dead_strip; PASS toolchain:two_step_objc; PASS toolchain:load_commands; PASS toolchain:bundle_plist; PASS hello (220ms); PASS files (119ms); PASS objc_foundation (333ms); PASS appkit_window (7657ms)

Screenshots:
- [appkit_window.png](toolchain/attempt-1/appkit_window.png)

## darling-mac-notes: known_issue

examples/darling-notes: compile NotesApp.m on Linux, bundle, and add 3 notes through `macbox --backend darling` boot/install/launch/screenshot/tap/type; assert via the app stdout (ADD lines) and pixel change.

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| mac-cc compiles NotesApp.m on Linux | pass | 0 | 0 |
| output is a Mach-O x86_64 executable | pass | Mach-O 64-bit x86_64 executable | NotesApp: Mach-O 64-bit x86_64 executable, flags:<NOUNDEFS\|DYLDLINK\|TWOLEVEL\|PIE> |
| mac-bundle makes NotesApp.app | pass | Contents/Info.plist + Contents/MacOS/NotesApp | NotesApp.app NotesApp.app/Contents/Info.plist NotesApp.app/Contents/MacOS/NotesApp |
| macbox boot exits 0 | pass | 0 | 0 |
| macbox install exits 0 | pass | 0 | {"code":0,"out":"{\n  \"action\": \"install\",\n  \"backend\": \"darling\",\n  \"ok\": true,\n  \"path\": \"/home/user/notes/NotesApp.app\"\n}\n"} |
| macbox launch exits 0 | pass | 0 | {"code":0,"out":"{\n  \"action\": \"launch\",\n  \"backend\": \"darling\",\n  \"bundle_id\": \"dev.macbox.notes\",\n  \"ok\": true\n}\n"} |
| status lists the app as running | pass | running includes dev.macbox.notes | {"backend":"darling","detail":"display :90 (Xvfb pid 5501, detached); darling warm; prefix /home/user/.darling; session /tmp/eval-darling-notes-state; running: [dev.macbox.notes]","platform":"macos","ready":true} |
| the "macbox Notes" window appears on the macbox display | pass | window | {"wid":"2097156","x":80,"y":278,"w":560,"h":442,"waited_ms":0} |
| macbox screenshot writes a PNG | pass | 0 | 0 |
| launched screenshot is not blank (> 10 colours) | pass | > 10 | 430 |
| app printed "window shown" | pass | window shown | MACBOX_PID_5519_0=85 Validation layer requested but not available. Ignoring... Failed to create /Users for shader cache (Permission denied)---disabling. libEGL warning: DRI3 error: Could not get DRI3  |
| macbox logs returns the app output | pass | lines from NotesApp | {   "lines": [     {       "message": "MACBOX_PID_5519_0=85",       "process": "NotesApp"     },     {       "message": "Validation layer requested but not available. Ignoring...",       "process": "NotesApp"     },      |
| first note added (ADD "Buy milk") | pass | Buy milk | Buy milk |
| all 3 notes added, in order | KNOWN ISSUE | ["Buy milk","Walk the dog","Ship macbox"] | ["Buy milk"] |
| screen changed after adding notes (> 500 px) | pass | > 500 | 706 |
| screen changed between note 1 and note 3 (> 200 px) | KNOWN ISSUE | > 200 | 8 |
| macbox terminate exits 0 | pass | 0 | 0 |
| macbox shutdown exits 0 | pass | 0 | 0 |

Known issue: examples/darling-notes/README.md: only the first note is added; the text field does not regain keyboard focus after the button click (Darling AppKit focus bug, being fixed)

Timings (ms): {"total":20082,"compile":438,"boot":500,"install":302,"launch":439,"window_wait":651,"add_note_1":2962,"add_note_2":2933,"add_note_3":2965}

Sandbox memory used: 500 MB; top RSS: mldr 212 MB, mldr 71 MB, Xvfb 64 MB, darlingserver 27 MB, mldr 24 MB, envd 24 MB, mldr 13 MB, systemd 12 MB

Screenshots:
- [01-launched.png](darling-mac-notes/attempt-1/01-launched.png)
- [02-after-add-1.png](darling-mac-notes/attempt-1/02-after-add-1.png)
- [03-after-add-2.png](darling-mac-notes/attempt-1/03-after-add-2.png)
- [04-after-add-3.png](darling-mac-notes/attempt-1/04-after-add-3.png)

## electron-todo: pass

Electron todo app built with `macbox build` (electron-builder --linux dir) and driven via `macbox --backend electron mcp`: add 3 items, assert "Items: 3" and the texts in ui_tree; plus an unsigned macOS .app built on Linux with a Mach-O main executable.

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| node/npm and Electron libraries installed | pass | 0 | {"code":0,"out":"v22.24.0\n10.9.9"} |
| npm install (electron, electron-builder) succeeds | pass | 0 | {"code":0,"out":"npm notice Changelog: https://github.com/npm/cli/releases/tag/v12.2.3\nnpm notice To update run: npm install -g npm@12.2.3\nnpm notice\n"} |
| macbox build (linux) exits 0 | pass | 0 | {"code":0,"err":""} |
| build artifact is a linux*-unpacked directory | pass | .../dist/linux-unpacked | /home/user/evaltodo/dist/linux-unpacked |
| the unpacked build contains an ELF executable | pass | ELF executable | rpreter /lib64/ld-linux-x86-64.so.2, for GNU/Linux 3.2.0, BuildID[sha1]=0c2d8e22ef5f2efb220631be0f0689b3e660b2e9, not stripped /home/user/evaltodo/dist/linux-unpacked/eval-todo:               ELF 64-bit LSB pie executabl |
| MCP session produced a transcript | pass | transcript | null |
| mcp boot succeeds | pass | success | {"error":null,"text":"Booted. Status:\n{\n  \"backend\": \"electron\",\n  \"platform\": \"linux\",\n  \"ready\": true,\n  \"detail\": \"display :99 (Xvfb, ours)\"\n}"} |
| mcp install succeeds | pass | success | {"error":null,"text":"Installed /home/user/evaltodo/dist/linux-unpacked (linux). Next: `launch` with the app's bundle id."} |
| mcp launch succeeds | pass | success | {"error":null,"text":"Launched dev.macbox.evaltodo. Take a `screenshot` to see it."} |
| ui_tree shows the "New todo" input | pass | label "New todo" | UI tree: 12 of 13 nodes shown (points). {"center":[450.0,306.5],"children":[{"center":[450.0,47.0],"children":[{"center":[66.3,47.0],"children":[{"frame":[0.0,0.0,0.0,0.0],"role":"InlineTextBox"}],"frame":[32.0,32.0,68.6 |
| ui_tree shows the "Add" button | pass | button "Add" | UI tree: 12 of 13 nodes shown (points). {"center":[450.0,306.5],"children":[{"center":[450.0,47.0],"children":[{"center":[66.3,47.0],"children":[{"frame":[0.0,0.0,0.0,0.0],"role":"InlineTextBox"}],"frame":[32.0,32.0,68.6 |
| ui_tree shows "Items: 0" before input | pass | Items: 0 | null |
| mcp shot_launched succeeds | pass | success | {"error":null,"text":"Screenshot 900x613 px (image/png, 10368 bytes). tap/swipe use device points, not these pixels; use `ui_tree` for exact coordinates."} |
| mcp focus_1 succeeds | pass | success | {"error":null,"text":"Tapped textbox \"New todo\" at (222, 98.5)."} |
| mcp type_1 succeeds | pass | success | {"error":null,"text":"Typed 8 characters."} |
| mcp add_1 succeeds | pass | success | {"error":null,"text":"Tapped button \"Add\" at (455.4296875, 98.5)."} |
| mcp focus_2 succeeds | pass | success | {"error":null,"text":"Tapped textbox \"New todo\" at (222, 98.5)."} |
| mcp type_2 succeeds | pass | success | {"error":null,"text":"Typed 12 characters."} |
| mcp add_2 succeeds | pass | success | {"error":null,"text":"Tapped button \"Add\" at (455.4296875, 98.5)."} |
| mcp focus_3 succeeds | pass | success | {"error":null,"text":"Tapped textbox \"New todo\" at (222, 98.5)."} |
| mcp type_3 succeeds | pass | success | {"error":null,"text":"Typed 11 characters."} |
| mcp add_3 succeeds | pass | success | {"error":null,"text":"Tapped button \"Add\" at (455.4296875, 98.5)."} |
| ui_tree shows "Items: 3" | pass | Items: 3 | Items: 3 |
| ui_tree lists "Buy milk" | pass | Buy milk | true |
| ui_tree lists "Walk the dog" | pass | Walk the dog | true |
| ui_tree lists "Ship macbox" | pass | Ship macbox | true |
| mcp shot_after succeeds | pass | success | {"error":null,"text":"Screenshot 900x613 px (image/png, 16855 bytes). tap/swipe use device points, not these pixels; use `ui_tree` for exact coordinates."} |
| screenshot changed after adding items (> 1000 px) | pass | > 1000 | 5233 |
| app console log has the 3 ADD lines | pass | ["ADD Buy milk","ADD Walk the dog","ADD Ship macbox"] | ng a mailbox from it. [stderr] main: [6780:1210/151043.177572:ERROR:one_copy_raster_buffer_provider.cc(348)] Creation of StagingBuffer's SharedImage failed. [stderr] main: [6780:1210/151043.177758:ERROR:shared_image_inte |
| mcp terminate succeeds | pass | success | {"error":null,"text":"Terminated dev.macbox.evaltodo."} |
| mcp shutdown succeeds | pass | success | {"error":null,"text":"Device shut down."} |
| macbox build --platform macos exits 0 | pass | 0 | {"code":0,"err":""} |
| macOS artifact is an .app | pass | *.app | /home/user/evaltodo/dist/mac-arm64/EvalTodo.app |
| the .app main executable is Mach-O (x86_64 or arm64) | pass | Mach-O 64-bit x86_64\|arm64 executable | exe=EvalTodo /home/user/evaltodo/dist/mac-arm64/EvalTodo.app/Contents/MacOS/EvalTodo: Mach-O 64-bit arm64 executable, flags:<NOUNDEFS\|DYLDLINK\|TWOLEVEL\|PIE> /home/user/evaltodo/dist/mac-arm64/EvalTodo.app/../../EvalTo |
| the .app is unsigned (no _CodeSignature) | pass | no _CodeSignature | null |

Timings (ms): {"total":162738,"install_node_and_libs":77482,"npm_install":22450,"macbox_build_linux":6135,"mcp_session_electron":4625,"mcp_flow":7796,"macbox_build_macos":46791}

Sandbox memory used: 465 MB; top RSS: mldr 71 MB, darlingserver 27 MB, mldr 24 MB, envd 24 MB, mldr 13 MB, systemd 12 MB, mldr 12 MB, mldr 10 MB

Notes:
- node v22.24.0 / npm 10.9.9
- macOS artifact: /home/user/evaltodo/dist/mac-arm64/EvalTodo.app; exe=EvalTodo | /home/user/evaltodo/dist/mac-arm64/EvalTodo.app/Contents/MacOS/EvalTodo: Mach-O 64-bit arm64 executable, flags:<NOUNDEFS|DYLDLINK|TWOLEVEL|PIE> | /home/user/evaltodo/dist/mac-arm64/EvalTodo.app/../../EvalTodo-1.0.0-arm64-mac.zip

Screenshots:
- [01-launched.png](electron-todo/attempt-1/01-launched.png)
- [02-three-items.png](electron-todo/attempt-1/02-three-items.png)

## electron-observe-act: pass

Electron todo app via `macbox --backend electron mcp` using the batched tools: observe(only_interactive) lists the input and Add button with frames; one act (tap_element, type, tap at the observed Add centre, wait_for_element "Items: 1") with observe shows "Items: 1" and the item; observe since:"last" reports unchanged parts.

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| MCP session produced a transcript | pass | transcript | null |
| mcp boot succeeds | pass | success | Booted. Status: {   "backend": "electron",   "platform": "linux",   "ready": true,   "detail": "display :99 (Xvfb, ours)" } |
| mcp install succeeds | pass | success | Installed /home/user/evaltodo/dist/linux-unpacked (linux). Next: `launch` with the app's bundle id. |
| mcp launch succeeds | pass | success | Launched dev.macbox.evaltodo. Take a `screenshot` to see it. |
| tools/list has observe, act and wait_for | pass | ["observe","act","wait_for"] | ["act","boot","build","doctor","install","launch","logs","observe","press_button","screenshot","shutdown","status","swipe","tap","tap_element","terminate","type_text","ui_tree","wait_for"] |
| observe succeeds | pass | success | state: t5e5c83efebf60c3b.s93d404f1e4db8645 (pass as `since` to skip unchanged parts next time) Screenshot 900x613 px image/png, 18141 bytes. 1 image px = 1 device point (screen 900x613 pt, scale 1.00x): image coordinates |
| observe header says "interactive only" | pass | UI (... interactive only ...) | UI (2 of 13 nodes, interactive only, device points; line = Role "label" id=identifier val=value @center_x,center_y widthxheight [off=disabled] [hidden] [+N=nodes below max_depth]): [omitted: 10 non-interactive hidden by  |
| observe lists the "New todo" text field with a frame | pass | "New todo" @x,y wxh | state: t5e5c83efebf60c3b.s93d404f1e4db8645 (pass as `since` to skip unchanged parts next time) Screenshot 900x613 px image/png, 18141 bytes. 1 image px = 1 device point (screen 900x613 pt, scale 1.00x): image coordinates |
| observe lists the "Add" button with a frame | pass | "Add" @x,y wxh | state: t5e5c83efebf60c3b.s93d404f1e4db8645 (pass as `since` to skip unchanged parts next time) Screenshot 900x613 px image/png, 18141 bytes. 1 image px = 1 device point (screen 900x613 pt, scale 1.00x): image coordinates |
| only_interactive leaves out the static "Items: 0" text | pass | no "Items: 0" | false |
| observe includes a screenshot image | pass | image content block | /tmp/eval-mcp-observe-act/shots/01-observe.png |
| act succeeds (isError false) | pass | success | act: 4 of 4 steps ok (33 ms). 1. ok tap_element "New todo": Tapped textbox "New todo" at (222, 98.5). (8 ms) 2. ok type (8 chars): Typed 8 characters. (1 ms) 3. ok tap (455.5, 98.5): Tapped (455.5, 98.5). (20 ms) 4. ok w |
| act step 1 (tap_element) reported ok | pass | 1. ok ... | 1. ok tap_element "New todo": Tapped textbox "New todo" at (222, 98.5). (8 ms) |
| act step 2 (type) reported ok | pass | 2. ok ... | 2. ok type (8 chars): Typed 8 characters. (1 ms) |
| act step 3 (tap) reported ok | pass | 3. ok ... | 3. ok tap (455.5, 98.5): Tapped (455.5, 98.5). (20 ms) |
| act step 4 (wait_for_element) reported ok | pass | 4. ok ... | 4. ok wait_for_element "Items: 1": Found StaticText "Items: 1" at (73.484375, 145.5) after 3 ms (1 checks). (3 ms) |
| act observe shows "Items: 1" | pass | Items: 1 | Items: 1 |
| act observe shows "Buy milk" inside a listitem | pass | listitem > StaticText "Buy milk" |     listitem @470,190.5 796x33 \|       StaticText "Buy milk" @111.5,190.5 79x21 |
| the "New todo" field was cleared after Add | pass | no val= on the field | textbox "New todo" at (222, 98.5). (8 ms) |
| act includes a screenshot image | pass | image content block | /tmp/eval-mcp-observe-act/shots/02-after-act.png |
| observe since:"last" succeeds and reports unchanged parts | pass | contains "unchanged" | Unchanged since `since`: nothing on screen changed. state: ta9667bb291b4ad34.s094eb92021131739 |
| mcp shutdown succeeds | pass | success | Device shut down. |

Timings (ms): {"total":4570,"mcp_session_observe-act":1989,"mcp_flow":3975,"observe_ms":277,"act_ms":314}

Sandbox memory used: 447 MB; top RSS: mldr 71 MB, darlingserver 27 MB, mldr 24 MB, envd 24 MB, mldr 13 MB, systemd 12 MB, mldr 12 MB, mldr 10 MB

Notes:
- reusing the electron-todo build at /home/user/evaltodo/dist/linux-unpacked
- act tapped Add at {"x":455.5,"y":98.5} (centre read from observe)

Screenshots:
- [01-observe.png](electron-observe-act/attempt-1/01-observe.png)
- [02-after-act.png](electron-observe-act/attempt-1/02-after-act.png)

## publish-dry-run: fail

`macbox publish --dry-run` on a synthetic .app (real arm64 iOS Mach-O, self-signed p12, synthetic profile): exit 0, an .ipa with Payload/<App>.app/Assets.car is written and signed by rcodesign, and the signed-ipa preflight reports 0 errors.

Attempts: fail -> fail (the last one is reported).

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| arm64 iOS Mach-O linked on Linux | pass | Mach-O 64-bit arm64 executable | EvalApp: Mach-O 64-bit arm64 executable, flags:<NOUNDEFS\|DYLDLINK\|TWOLEVEL\|PIE> |
| fixtures prepared (bundle, icon, p12, profile) | pass | 0 | w-r--r--  1 user user      227 Dec 10 15:11 libSystem.tbd -rw-r--r--  1 user user      114 Dec 10 15:11 main.c -rw-r--r--  1 user user      528 Dec 10 15:11 main.o -rw-r--r--  1 user user     1128 Dec 10 15:11 profile.pl |
| macbox publish --dry-run exits 0 | **FAIL** | 0 | 1 |
| the .app preflight ran and reported | **FAIL** | preflight of the .app (before packaging): ... | null |
| packaging was reached ("packaged App Store ipa") | pass | packaged App Store ipa | null |
| report says upload skipped (dry run) | **FAIL** | upload: skipped (dry run) | null |
| no network / App Store Connect key was needed | pass | no ASC key error | null |
| EvalApp.ipa was written | pass | zip | zip |
| ipa has Payload/EvalApp.app/Assets.car | pass | Payload/EvalApp.app/Assets.car | null |
| ipa has embedded.mobileprovision | pass | embedded.mobileprovision | null |
| ipa has _CodeSignature/CodeResources (rcodesign signed the bundle) | pass | _CodeSignature/CodeResources | null |
| Info.plist got CFBundleIconName | pass | AppIcon (any) | AppIcon |
| Info.plist stamped with DT* keys from the Xcode identity | pass | DTXcode=2610 DTSDKName=iphoneos26.1 | {"dtx":"2610","sdk":"iphoneos26.1"} |
| ITSAppUsesNonExemptEncryption=false set | pass | False | False |
| the executable carries a CMS signature | pass | cms present | - slot: Entitlements (5)         - slot: DER Entitlements (7)         - slot: CMS Signature (65536)           identifier: dev.macbox.evalapp           team_name: EVALTEAM01           - 'Entitlements (5): 541a403251dba84e |
| the signed .ipa preflight ran with 0 errors | **FAIL** | preflight of the signed .ipa: 0 error(s) | null |

Timings (ms): {"total":5250,"rcodesign_install":775,"publish_dry_run":1464}

Sandbox memory used: 465 MB; top RSS: mldr 71 MB, darlingserver 27 MB, mldr 24 MB, envd 23 MB, mldr 13 MB, systemd 12 MB, mldr 12 MB, mldr 10 MB

Notes:
- rcodesign: apple-codesign 0.29.0
- macbox publish --dry-run exit 1

## uikit-tap: pass

Darling UIKit built from source (runtime/ios/scripts) + uikit_tap.m on Linux; launched and tapped twice through `macbox --backend darling`; asserts TAP 1/TAP 2 in the app log and the label change in screenshots.

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| UIKit compiles with 0 failures | pass | fail=0 | uikit compile: 23 files, 6013 ms, fail=0 |
| UIKit.framework is a Mach-O x86_64 dylib | pass | Mach-O dylib | /home/user/uikout/fw/UIKit.framework/Versions/A/UIKit: Mach-O 64-bit x86_64 dynamically linked shared library, flags:<NOUNDEFS\|DYLDLINK\|TWOLEVEL\|NO_REEXPORTED_DYLIBS> |
| uikit_tap is a Mach-O x86_64 executable | pass | Mach-O executable | /home/user/uikout/uikit_tap:                           Mach-O 64-bit x86_64 executable, flags:<NOUNDEFS\|DYLDLINK\|TWOLEVEL\|PIE> |
| install_uikit.sh puts UIKit in the prefix | pass | rc=0 + listing | rc=0 drwxr-xr-x  2 user  user    4096 Dec 10 15:14 . drwxr-xr-x  3 user  user    4096 Dec 10 15:14 .. -rwxr-xr-x  1 user  user  123480 Dec 10 15:14 UIKit |
| mac-bundle wraps uikit_tap into an .app | pass | 0 | 0 |
| macbox boot/install/launch exit 0 | pass | [0,0,0] | [0,0,0] |
| app logged "uikit_tap: launched" | pass | uikit_tap: launched | MACBOX_PID_12494_0=34 Validation layer requested but not available. Ignoring... Failed to create /Users for shader cache (Permission denied)---disabling. libEGL warning: DRI3 error: Could not get DRI3 device libEGL warni |
| blue "Tap me" button found in the screenshot | pass | ~200x80 box | 200 80 +95 +400 |
| macbox tap 1 exits 0 | pass | 0 | 0 |
| macbox tap 2 exits 0 | pass | 0 | 0 |
| log has "TAP 1 received" | pass | TAP 1 | TAP 1 received (sender UIButton) \| TAP 2 received (sender UIButton) |
| log has "TAP 2 received" | pass | TAP 2 | TAP 1 received (sender UIButton) \| TAP 2 received (sender UIButton) |
| a tap outside the button is not counted (no TAP 3) | pass | no TAP 3 | 2 |
| label changed after tap 1 (> 300 px differ) | pass | > 300 | 2032 |
| label changed after tap 2 (> 50 px differ) | pass | > 50 | 129 |
| macbox shutdown exits 0 | pass | 0 | 0 |

Timings (ms): {"total":148806,"setup_sdk":116134,"clone_darling_head":5678,"build_uikit":6838,"install_uikit":1831,"boot":450,"launch":446}

Sandbox memory used: 542 MB; top RSS: mldr 201 MB, mldr 73 MB, Xvfb 64 MB, darlingserver 26 MB, mldr 24 MB, envd 24 MB, mldr 14 MB, mldr 13 MB

Notes:
- first window on :90: {"wid":"543","x":0,"y":0,"w":1280,"h":800,"waited_ms":0}
- button bbox 200x80+95+400; tapping (195, 440)

Screenshots:
- [01-launched.png](uikit-tap/attempt-1/01-launched.png)
- [02-after-tap-1.png](uikit-tap/attempt-1/02-after-tap-1.png)
- [03-after-tap-2.png](uikit-tap/attempt-1/03-after-tap-2.png)
