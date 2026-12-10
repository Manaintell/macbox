# macbox eval report

- Commit: `6ba5c1a4ac0a909cd10fe69c8f1b3640bf1465d8` (tested from `git archive`; uncommitted changes are not included)
- Template: `macbox-darling-6g`, started 2026-12-10T14:34:48.448Z, wall time 6.2 min
- Setup (upload + rustup + `cargo build -p macbox-cli`): ok, {"upload_source":4673,"rustup":11555,"cargo_build_macbox_cli":52805}
- **Pass rate: 5/5 scored scenarios** (pass / (pass + fail)); known_issue 1, skipped 0. Assertions: 110/112 passed (2 failing as known issues).

| Scenario | Status | Attempts | Assertions | Key values | Time |
|---|---|---|---|---|---|
| mcp-contract | **pass** | 1 | 24/24 | tools: 19 | 3 s |
| toolchain | **pass** | 1 | 3/3 | pass=9 fail=0 skip=0 | 12 s |
| darling-mac-notes | **known_issue** | 1 | 16/18 | ADD lines: ["Buy milk"] | 21 s |
| electron-todo | **pass** | 1 | 35/35 | Items: 3; mac .app exe: Mach-O 64-bit arm64 | 120 s |
| publish-dry-run | **pass** | 1 | 16/16 | exit 0; preflight of the signed .ipa: 0 error(s), 0 warning(s); Assets.car yes | 9 s |
| uikit-tap | **pass** | 1 | 16/16 | TAP1 yes, TAP2 yes | 131 s |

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

Timings (ms): {"total":2639,"mcp_session_contract":718,"tools_list_ms":2}

Sandbox memory used: 408 MB; top RSS: mldr 71 MB, darlingserver 26 MB, envd 25 MB, mldr 24 MB, mldr 13 MB, systemd 12 MB, mldr 12 MB, mldr 10 MB

## toolchain: pass

runtime/tests/darwin-bins/run_tests.sh: mac-cc builds C/ObjC/AppKit test programs on Linux, they run under Darling, 9/9 checks pass.

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| run_tests.sh exit status 0 | pass | 0 | 0 |
| 9 of 9 checks pass | pass | pass=9 fail=0 | pass=9 fail=0 skip=0 |
| no skipped checks | pass | 0 | 0 |

Timings (ms): {"total":12309,"run_tests":10897}

Sandbox memory used: 412 MB; top RSS: mldr 71 MB, darlingserver 27 MB, envd 25 MB, mldr 24 MB, mldr 13 MB, systemd 12 MB, mldr 12 MB, mldr 10 MB

Notes:
- summary: PASS toolchain:build_version; PASS toolchain:marker_dead_strip; PASS toolchain:two_step_objc; PASS toolchain:load_commands; PASS toolchain:bundle_plist; PASS hello (190ms); PASS files (109ms); PASS objc_foundation (346ms); PASS appkit_window (7832ms)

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
| status lists the app as running | pass | running includes dev.macbox.notes | {"backend":"darling","detail":"display :90 (Xvfb pid 5448, detached); darling warm; prefix /home/user/.darling; session /tmp/eval-darling-notes-state; running: [dev.macbox.notes]","platform":"macos","ready":true} |
| the "macbox Notes" window appears on the macbox display | pass | window | {"wid":"2097156","x":80,"y":278,"w":560,"h":442,"waited_ms":0} |
| macbox screenshot writes a PNG | pass | 0 | 0 |
| launched screenshot is not blank (> 10 colours) | pass | > 10 | 430 |
| app printed "window shown" | pass | window shown | MACBOX_PID_5466_0=85 Validation layer requested but not available. Ignoring... Failed to create /Users for shader cache (Permission denied)---disabling. libEGL warning: DRI3 error: Could not get DRI3  |
| macbox logs returns the app output | pass | lines from NotesApp | {   "lines": [     {       "message": "MACBOX_PID_5466_0=85",       "process": "NotesApp"     },     {       "message": "Validation layer requested but not available. Ignoring...",       "process": "NotesApp"     },      |
| first note added (ADD "Buy milk") | pass | Buy milk | Buy milk |
| all 3 notes added, in order | KNOWN ISSUE | ["Buy milk","Walk the dog","Ship macbox"] | ["Buy milk"] |
| screen changed after adding notes (> 500 px) | pass | > 500 | 706 |
| screen changed between note 1 and note 3 (> 200 px) | KNOWN ISSUE | > 200 | 8 |
| macbox terminate exits 0 | pass | 0 | 0 |
| macbox shutdown exits 0 | pass | 0 | 0 |

Known issue: examples/darling-notes/README.md: only the first note is added; the text field does not regain keyboard focus after the button click (Darling AppKit focus bug, being fixed)

Timings (ms): {"total":21193,"compile":403,"boot":577,"install":307,"launch":437,"window_wait":643,"add_note_1":3261,"add_note_2":3304,"add_note_3":3271}

Sandbox memory used: 492 MB; top RSS: mldr 212 MB, mldr 71 MB, Xvfb 64 MB, darlingserver 27 MB, envd 24 MB, mldr 24 MB, mldr 13 MB, systemd 12 MB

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
| app console log has the 3 ADD lines | pass | ["ADD Buy milk","ADD Walk the dog","ADD Ship macbox"] | ng a mailbox from it. [stderr] main: [6752:1210/143745.654502:ERROR:one_copy_raster_buffer_provider.cc(348)] Creation of StagingBuffer's SharedImage failed. [stderr] main: [6752:1210/143745.654552:ERROR:shared_image_inte |
| mcp terminate succeeds | pass | success | {"error":null,"text":"Terminated dev.macbox.evaltodo."} |
| mcp shutdown succeeds | pass | success | {"error":null,"text":"Device shut down."} |
| macbox build --platform macos exits 0 | pass | 0 | {"code":0,"err":""} |
| macOS artifact is an .app | pass | *.app | /home/user/evaltodo/dist/mac-arm64/EvalTodo.app |
| the .app main executable is Mach-O (x86_64 or arm64) | pass | Mach-O 64-bit x86_64\|arm64 executable | exe=EvalTodo /home/user/evaltodo/dist/mac-arm64/EvalTodo.app/Contents/MacOS/EvalTodo: Mach-O 64-bit arm64 executable, flags:<NOUNDEFS\|DYLDLINK\|TWOLEVEL\|PIE> /home/user/evaltodo/dist/mac-arm64/EvalTodo.app/../../EvalTo |
| the .app is unsigned (no _CodeSignature) | pass | no _CodeSignature | null |

Timings (ms): {"total":119977,"install_node_and_libs":46100,"npm_install":15292,"macbox_build_linux":3744,"mcp_session_electron":4999,"mcp_flow":7054,"macbox_build_macos":45645}

Sandbox memory used: 453 MB; top RSS: mldr 71 MB, darlingserver 27 MB, envd 26 MB, mldr 24 MB, mldr 13 MB, systemd 12 MB, mldr 12 MB, mldr 10 MB

Notes:
- node v22.24.0 / npm 10.9.9
- macOS artifact: /home/user/evaltodo/dist/mac-arm64/EvalTodo.app; exe=EvalTodo | /home/user/evaltodo/dist/mac-arm64/EvalTodo.app/Contents/MacOS/EvalTodo: Mach-O 64-bit arm64 executable, flags:<NOUNDEFS|DYLDLINK|TWOLEVEL|PIE> | /home/user/evaltodo/dist/mac-arm64/EvalTodo.app/../../EvalTodo-1.0.0-arm64-mac.zip

Screenshots:
- [01-launched.png](electron-todo/attempt-1/01-launched.png)
- [02-three-items.png](electron-todo/attempt-1/02-three-items.png)

## publish-dry-run: pass

`macbox publish --dry-run` on a synthetic .app (real arm64 iOS Mach-O, self-signed p12, synthetic profile): an .ipa with Payload/<App>.app/Assets.car is written, rcodesign signs it, and the app and ipa preflights run.

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| arm64 iOS Mach-O linked on Linux | pass | Mach-O 64-bit arm64 executable | EvalApp: Mach-O 64-bit arm64 executable, flags:<NOUNDEFS\|DYLDLINK\|TWOLEVEL\|PIE> |
| fixtures prepared (bundle, icon, p12, profile) | pass | 0 | w-r--r--  1 user user      227 Dec 10 14:38 libSystem.tbd -rw-r--r--  1 user user      114 Dec 10 14:38 main.c -rw-r--r--  1 user user      528 Dec 10 14:38 main.o -rw-r--r--  1 user user     1128 Dec 10 14:38 profile.pl |
| macbox publish --dry-run exits 0 | pass | 0 | 0 |
| the .app preflight ran and reported | pass | preflight of the .app (before packaging): ... | preflight of the .app (before packaging): 2 error(s), 2 warning(s), 2 info |
| packaging was reached ("packaged App Store ipa") | pass | packaged App Store ipa | null |
| report says upload skipped (dry run) | pass | upload: skipped (dry run) | null |
| no network / App Store Connect key was needed | pass | no ASC key error | null |
| EvalApp.ipa was written | pass | zip | zip |
| ipa has Payload/EvalApp.app/Assets.car | pass | Payload/EvalApp.app/Assets.car | null |
| ipa has embedded.mobileprovision | pass | embedded.mobileprovision | null |
| ipa has _CodeSignature/CodeResources (rcodesign signed the bundle) | pass | _CodeSignature/CodeResources | null |
| Info.plist got CFBundleIconName | pass | AppIcon (any) | AppIcon |
| Info.plist stamped with DT* keys from the Xcode identity | pass | DTXcode=2610 DTSDKName=iphoneos26.1 | {"dtx":"2610","sdk":"iphoneos26.1"} |
| ITSAppUsesNonExemptEncryption=false set | pass | False | False |
| the executable carries a CMS signature | pass | cms present | - slot: Entitlements (5)         - slot: DER Entitlements (7)         - slot: CMS Signature (65536)           identifier: dev.macbox.evalapp           - 'Entitlements (5): 541a403251dba84e1580df009fd559bd9fde746314549ebf |
| the signed .ipa preflight ran with 0 errors | pass | preflight of the signed .ipa: 0 error(s) | preflight of the signed .ipa: 0 error(s), 0 warning(s) |

Timings (ms): {"total":9051,"rcodesign_install":4422,"publish_dry_run":1557}

Sandbox memory used: 459 MB; top RSS: mldr 71 MB, darlingserver 27 MB, envd 26 MB, mldr 24 MB, mldr 13 MB, systemd 12 MB, mldr 12 MB, mldr 10 MB

Notes:
- rcodesign: apple-codesign 0.29.0
- macbox publish --dry-run exit 0
- preflight of the .app (before packaging): 2 error(s), 2 warning(s), 2 info: error[icon-name-missing]: Info.plist has no CFBundleIconName; apps built with the iOS 11+ SDK must supply icons in an asset catalog (ITMS-90713) | error[assets-car-missing]: the app has no Assets.car (compiled asset catalog with the app icon) | warning[export-compliance]: ITSAppUsesNonExemptEncryption is not set: App Store Connect will ask the export-compliance questions for every build, and TestFlight distribution waits until they are answered | warning[xcode-stamps-missing]: Info.plist is missing keys Xcode adds (DTCompiler, DTPlatformBuild, DTPlatformName, DTPlatformVersion, DTSDKBuild, DTSDKName, DTXcode, DTXcodeBuild); App Store Connect may reject the build with "Unsupported SDK or Xcode version" (ITMS-90534) (the .app errors are the icon/Assets.car that packaging then adds from --icon)
- preflight of the signed .ipa: 0 error(s), 0 warning(s); the self-signed (non-Apple) certificate was not flagged by the offline preflight

## uikit-tap: pass

Darling UIKit built from source (runtime/ios/scripts) + uikit_tap.m on Linux; launched and tapped twice through `macbox --backend darling`; asserts TAP 1/TAP 2 in the app log and the label change in screenshots.

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| UIKit compiles with 0 failures | pass | fail=0 | uikit compile: 23 files, 6236 ms, fail=0 |
| UIKit.framework is a Mach-O x86_64 dylib | pass | Mach-O dylib | /home/user/uikout/fw/UIKit.framework/Versions/A/UIKit: Mach-O 64-bit x86_64 dynamically linked shared library, flags:<NOUNDEFS\|DYLDLINK\|TWOLEVEL\|NO_REEXPORTED_DYLIBS> |
| uikit_tap is a Mach-O x86_64 executable | pass | Mach-O executable | /home/user/uikout/uikit_tap:                           Mach-O 64-bit x86_64 executable, flags:<NOUNDEFS\|DYLDLINK\|TWOLEVEL\|PIE> |
| install_uikit.sh puts UIKit in the prefix | pass | rc=0 + listing | rc=0 drwxr-xr-x  2 user  user    4096 Dec 10 14:40 . drwxr-xr-x  3 user  user    4096 Dec 10 14:40 .. -rwxr-xr-x  1 user  user  123480 Dec 10 14:40 UIKit |
| mac-bundle wraps uikit_tap into an .app | pass | 0 | 0 |
| macbox boot/install/launch exit 0 | pass | [0,0,0] | [0,0,0] |
| app logged "uikit_tap: launched" | pass | uikit_tap: launched | MACBOX_PID_12284_0=34 Validation layer requested but not available. Ignoring... Failed to create /Users for shader cache (Permission denied)---disabling. libEGL warning: DRI3 error: Could not get DRI3 device libEGL warni |
| blue "Tap me" button found in the screenshot | pass | ~200x80 box | 200 80 +95 +400 |
| macbox tap 1 exits 0 | pass | 0 | 0 |
| macbox tap 2 exits 0 | pass | 0 | 0 |
| log has "TAP 1 received" | pass | TAP 1 | TAP 1 received (sender UIButton) \| TAP 2 received (sender UIButton) |
| log has "TAP 2 received" | pass | TAP 2 | TAP 1 received (sender UIButton) \| TAP 2 received (sender UIButton) |
| a tap outside the button is not counted (no TAP 3) | pass | no TAP 3 | 2 |
| label changed after tap 1 (> 300 px differ) | pass | > 300 | 2032 |
| label changed after tap 2 (> 50 px differ) | pass | > 50 | 129 |
| macbox shutdown exits 0 | pass | 0 | 0 |

Timings (ms): {"total":130993,"setup_sdk":100295,"clone_darling_head":2932,"build_uikit":7094,"install_uikit":1828,"boot":491,"launch":418}

Sandbox memory used: 536 MB; top RSS: mldr 202 MB, mldr 72 MB, Xvfb 65 MB, darlingserver 26 MB, envd 25 MB, mldr 24 MB, mldr 14 MB, mldr 13 MB

Notes:
- first window on :90: {"wid":"543","x":0,"y":0,"w":1280,"h":800,"waited_ms":0}
- button bbox 200x80+95+400; tapping (195, 440)

Screenshots:
- [01-launched.png](uikit-tap/attempt-1/01-launched.png)
- [02-after-tap-1.png](uikit-tap/attempt-1/02-after-tap-1.png)
- [03-after-tap-2.png](uikit-tap/attempt-1/03-after-tap-2.png)
