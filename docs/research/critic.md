# Critic corrections (these OVERRIDE the per-repo reports)

- [rcodesign] The scope syntax is wrong. The report lists the documented scope as `main`, but the parser only accepts `@main` for the main scope. A bare `main:` prefix is parsed as a bundle-relative Path scope.
  - **Corrected:** split_scoped_value splits on the first ':'. A value with no colon gets scope "@main". SettingsScope::try_from treats only the exact string "@main" as Main. Any other '@'-prefixed string is a multi-arch index or cpu_type, and everything else is a Path, optionally `path@<arch>`. So macbox must pass `-e @main:/abs/ent.plist`, never `-e main:...`. A bare path with no colon also works, but only if the path itself has no ':' in it. The doc comment at cli/mod.rs:2176 that says `main` is stale.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:1193-1203; apple-codesign/src/signing_settings.rs:184-212_
- [vphone-linux] Gap: how the host reaches WDA or any TCP port in the guest. The report says networking is unverifiable because the submodules are empty, and does not mention that the launcher forwards extra QEMU args.
  - **Corrected:** run-vphone.sh appends "$@" after its own args (`exec "$QEMU" -M "$machine" "${args[@]}" "$@"`), so extra QEMU flags pass straight through. vphone-ios-runner uses this to add `-nic "user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:${WDA_PORT}-:8100"`, and WDA then answers on http://127.0.0.1:$WDA_PORT. An equivalent form is `-netdev user,id=n0,hostfwd=tcp:127.0.0.1:8100-:8100 -device virtio-net-pci,netdev=n0,romfile=`. vphone-linux's README still lists networking as 'Untested'.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:239,241; YahiaAngelo_vphone-linux/README.md:126; sarut0bi_vphone-ios-runner/ci/vphone-ci-run.sh:143-147; sarut0bi_vphone-ios-runner/perf/gcp/criu-try.sh:39-40_
- [vphone-ios-runner] apps.launch params are listed as unknown, but they are present in vphone-linux.
  - **Corrected:** apps.launch takes params {"bundle_id": "<id>"} plus an optional "url" (e.g. calshow://). Passing a URL skips vphoned's slow running-apps listing.  
  _source: YahiaAngelo_vphone-linux/tools/install-ipa.py:86-88; YahiaAngelo_vphone-linux/tools/switch-latency.sh:11; YahiaAngelo_vphone-linux/docs/TOOLS.md:88_
- [vphone-ios-runner] It is listed as unknown whether vphoned has screenshot or input RPCs.
  - **Corrected:** vphoned has them. screen.screenshot with params {} returns result.data as a base64 JPEG; the client uses timeout=60. input.tap takes {x,y} in points. input.swipe takes {x1,y1,x2,y2,seconds,steps}, e.g. seconds=.7, steps=20. input.button takes {name}. device.screen returns {width,height}, e.g. {"width":430,"height":932}.  
  _source: YahiaAngelo_vphone-linux/tools/window/vphone-window.py:315-331; YahiaAngelo_vphone-linux/docs/APP-DEVELOPMENT.md:139-141; YahiaAngelo_vphone-linux/tools/window/test_vsock.py:294_
- [vphone-linux] The logs.syslog entry leaves out the server-side cap on `seconds`.
  - **Corrected:** logs.syslog takes params {seconds, process, max_lines}; app-logs.py uses max_lines=5000. It returns {entries:[{date,level,subsystem,category,message}], truncated}. vphoned rejects seconds outside 0.1-60 with "seconds must be 0.1–60", so longer captures need repeated calls of 60 s or less. Set the client socket timeout to seconds+60.  
  _source: YahiaAngelo_vphone-linux/tools/app-logs.py:45-80; sarut0bi_vphone-ios-runner/docs/05-pitfalls.md:39_
- [vphone-ios-runner] The recommendation says to use 'POST /wda/tap for coordinates' with no session prefix. That route is session-only.
  - **Corrected:** Tap is POST /session/{sid}/wda/tap with body {x,y} in points. The route is registered without .withoutSession, so the bare /wda/tap returns 404 'unknown command'. Screenshots can use the session-less GET /screenshot; the runner itself uses GET {S}/screenshot. Every WDA request with a body must carry Content-Length, because WDA rejects chunked bodies with 'Transfer-Encoding is not supported'.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBElementCommands.m:119; sarut0bi_vphone-ios-runner/tests/http.mjs:12-15; sarut0bi_vphone-ios-runner/tests/testapp.mjs:76_
- [vphone-linux] Several details of the vphoned HTTP framing are imprecise: when to send Content-Type, how to read the response, and how hybrid-vsock replies are framed.
  - **Corrected:** Content-Type and Content-Length are sent only when there is a body; GET /v1/health sends just the Host and Connection: close headers. In UDS hybrid mode the 'OK <n>' line arrives in front of the HTTP status line, and vphoned.sh strips everything up to the first blank line. Stop reading at Content-Length and do not wait for EOF: vphoned keeps the socket open for about 30 s after replying. Python guest-read.py reads to EOF and only works because of its 600 s timeout. GET /v1/files/content closes without a reply after its first 64 KiB chunk.  
  _source: YahiaAngelo_vphone-linux/tools/vphoned.sh:11-12,30-39; YahiaAngelo_vphone-linux/tools/window/vphone-window.py:129-131; YahiaAngelo_vphone-linux/tools/guest-read.py:1-3; sarut0bi_vphone-ios-runner/docs/05-pitfalls.md:37_
- [vphone-linux] The install path and the xtool output path were not tied together end to end.
  - **Corrected:** Running `xtool dev build --ipa` in the package directory writes xtool/<Product>.ipa, unsigned. install-ipa.py uploads it with PUT /v1/files/content?path=/var/root/Library/Caches/<basename>.ipa, then calls apps.install {path}, where vphoned signs the app in the guest, then apps.launch {bundle_id}. Use `dev build --ipa`, not `dev run`. xtool persists the artifact to URL("xtool")/<lastPathComponent>.  
  _source: YahiaAngelo_vphone-linux/docs/APP-DEVELOPMENT.md:77-92; YahiaAngelo_vphone-linux/tools/install-ipa.py:71-88; xtool-org_xtool/Sources/PackLib/Packer.swift:130; xtool-org_xtool/Sources/XToolSupport/DevCommand.swift:184_
- [vphone-linux] The QMP fallback details were checked against the source. They are correct but missing optional parameters.
  - **Corrected:** qmp.py swipe takes optional MS (default 300) and STEPS (default 20), and sends an abs move followed by a 50 ms sleep before pressing. Its `key` op sends one send-key per qcode with 0.3 s between them. Home is a middle-button press, a 0.1 s sleep, then release. The coordinate grid is fixed at W,H = 1290,2796 and scaled to 0..32767.  
  _source: YahiaAngelo_vphone-linux/tools/qmp.py:16,41-86_

## Still unknown

- How to build or obtain a WDA build and wda.xctestconfiguration without macOS. The runner takes a prebuilt WDA and an NSKeyedArchiver config built on macOS (docs/03-webdriveragent.md:53-60), and the config must come from the same Xcode as the DDI. Neither repo shows how to produce it on Linux.
- Neither repo has a vphoned RPC for the UI hierarchy, accessibility or text typing. The UI tree and typing are only available through WDA (GET /source?format=json, POST /session/{sid}/wda/keys) or QMP send-key qcodes.
- The shape of the GET /v1/device and device.snapshot responses, and the full vphoned method catalog. The server source and vphone-cli's vphoned_http_api.md are not in the checked-out repos.
- The resolution and scale of screen.screenshot's JPEG, and whether it accepts quality or format params.
- The numeric values of WDA's XCUIApplicationState come from Apple headers and are not in the repo.
- Whether QMP screendump returns real frames under GFX=1 WINDOW=0 headless with lavapipe. The runner only uses screendump to write a .ppm, which suggests it works but is not an explicit test.
- The exact Linux socket option constants for SO_VM_SOCKETS_BUFFER_MAX_SIZE (2) and SO_VM_SOCKETS_BUFFER_SIZE (0) come from socat args and Python's socket module names. Neither repo states the numeric mapping from kernel headers.
- rmcp 3.13.0 has not been compiled or checked against crates.io.
