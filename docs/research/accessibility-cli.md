# accessibility-cli

accessibility-cli is at https://github.com/DioxusLabs/accessibility-cli. It is dual-licensed "MIT OR Apache-2.0" and written in Rust (edition 2024): a Cargo workspace with a CLI, a library called accessibility-core, a server called accessibility-serve, and one low-level -sys crate per platform. I cloned it at commit bf169cf (2026-11-24) to /private/tmp/claude-501/s/289008262194/scratchpad/src/accessibility-cli. On macOS it reads the UI tree through AXUIElement (objc2-application-services) and acts with AXPress, AXShowMenu, AXRaise, AXConfirm and AXCancel. Pixel clicks and keys go to a single process through CoreGraphics or SkyLight `SLEventPostToPid`, so the shared cursor doesn't move. Window screenshots use CGWindowListCreateImage. For the iOS Simulator it loads Apple's private frameworks with dlopen at runtime: AccessibilityPlatformTranslation (the AXPTranslator singleton) for the tree and hit-testing, CoreSimulator, and SimulatorKit. Taps, swipes and buttons go through SimulatorKit's private touch-input path (IndigoHID / SimDeviceLegacyHIDClient), and the screen image comes straight from the simulator's framebuffer (IOSurface). It also has a `serve-sim` command that streams the simulator to a browser over WebRTC or H.264. It is young: about 104 stars, 4 forks, 112 commits, created about 2026-04-30, version 0.1.0, and it looks unpublished on crates.io. Its own notes say iOS simulator keyboard input will silently stop working on Xcode 27. Recommendation: vendor it (pin a commit and build the CLI as a separate helper binary) and wrap its JSON output in macbox. Don't add it as a library dependency now, and don't rewrite it in Swift.

## Facts

- **Repo / provenance**: Devin's Mac/iOS computer use is built on the open-source accessibility-cli from Dioxus, which supplies 'accessibility, input, and capture primitives'. The post says Dioxus is 'now a part of Cognition' and links the repo github.com/DioxusLabs/accessibility-cli.  
  _source: https://devin.ai/blog/devin-gets-a-mac_
- **License (SPDX)**: Cargo workspace license is "MIT OR Apache-2.0" (dual, the user picks). The repo includes LICENSE-MIT ('Copyright (c) Dioxus Labs') and LICENSE-APACHE, and the README says the same. Every package sets license.workspace = true.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/accessibility-cli/Cargo.toml:16; README.md (License section); LICENSE-MIT:3_
- **Language / structure**: Rust, edition 2024. Workspace members: accessibility-{android,linux,macos,windows,ios}-sys, accessibility-core (App/Locator API), accessibility-serve, accessibility-cli. About 40.6k lines of Rust, plus a small Objective-C file for block shims (accessibility-ios-sys/src/macos/blocks.m) and a build script. Built on objc2 0.6 / objc2-* 0.3, tokio, clap 4, axum, webrtc 0.14 and accesskit 0.22.  
  _source: Cargo.toml:1-100; packages/accessibility-ios-sys/Cargo.toml:33_
- **Toolchain compatibility with macbox**: accessibility-cli uses edition 2024, which needs Rust 1.85 or newer. macbox's root Cargo.toml declares edition 2021 and rust-version 1.80, so linking it as a library would force macbox to raise its minimum Rust version.  
  _source: accessibility-cli Cargo.toml:15; /Users/krishnabenna/mac-template/Cargo.toml:15,17_
- **CLI shape**: Mostly a flag-driven interface: --platform mac|win|ios|linux|android, --pid, --udid (default: first booted simulator), --serial, --hit x,y, --tap x,y (iOS, via accessibility), --depth, --interactive, --visible, --list-windows, --format tree|json|llm|llm-query (aliases --json/--llm/--llm-query), --structure, --screenshot, --screenshot-screen, --annotate, --label, --overlay, --grid-size, -q/--query <CSS-like selector>, --click/--press <sel>, --focus, --blur, --type <sel> <text>, --key <keystroke> <sel>, --mouse-click x,y[,button], --listen [--listen-filter focus,value,...], --timeout MS (default 30000, polls until a match), and --poll-interval. iOS-only flags: --hid-tap, --hid-swipe, --hid-home, --hid-lock, --hid-siri, --hid-side. Subcommands: serve-sim (live simulator video, input and element inspection in a browser) and serve-emulator.  
  _source: packages/accessibility-cli/src/lib.rs:1366-1438, 1500-1710, 1852-1890_
- **JSON output format**: The tree output is an ElementTree {version, pid?, app_name?, root: Element, element_count}. Each Element has {id, role, title?, description?, value?, url?, help?, role_description?, identifier?, native_id?, bounds?, enabled, focused, checked?, actions[], children[]}. Optional fields are left out when empty. Selectors are CSS-like, e.g. Button[title='5'] or StaticText[value*='8'].  
  _source: packages/accessibility-core/src/accessibility/types.rs:126-301; README.md library example_
- **macOS AX query/actions**: Wraps AXUIElement through objc2-application-services. Actions are named AX constants (AXPress, AXShowMenu, AXRaise, AXConfirm, AXCancel) run via perform_action. It also uses AXUIElementsForSearchPredicate and the private _AXUIElementGetWindow, loaded at runtime.  
  _source: packages/accessibility-core/src/platform/macos.rs:143-147; packages/accessibility-macos-sys/src/macos/ax.rs:550_
- **macOS input/capture**: Keyboard input, pixel clicks and window screenshots go to one process ID, through CoreGraphics and the private SkyLight SLEventPostToPid (loaded at runtime). The shared cursor doesn't move and windows covering the target aren't captured. Window screenshots use CGWindowListCreateImage, which Apple deprecates.  
  _source: README.md (Platform support paragraph); packages/accessibility-macos-sys/src/macos/symbols.rs, events.rs, window.rs:12_
- **iOS Simulator targeting**: Loads /System/Library/PrivateFrameworks/AccessibilityPlatformTranslation.framework, CoreSimulator (/Library/Developer/PrivateFrameworks first, then DEVELOPER_DIR), and SimulatorKit (it checks both the Xcode 27 SharedFrameworks location and the older PrivateFrameworks one). The tree and hit tests come from the AXPTranslator singleton, using a bridge delegate token and a callback selector (accessibilityTranslationDelegateBridgeCallbackWithToken:). Input goes through IndigoHID / SimDeviceLegacyHIDClient. The screen image comes from the framebuffer IOSurface and is encoded with VideoToolbox.  
  _source: packages/accessibility-ios-sys/src/lib.rs:1-80; packages/accessibility-ios-sys/src/macos/dispatcher.rs:5,109-144,275; packages/accessibility-ios-sys/src/macos/hid.rs; framebuffer.rs_
- **iOS Simulator AX limits**: The tree only covers the frontmost app, so the status bar and WKWebView/Safari content are missing. Hit tests do reach web content, so there is a point-grid scan (?scan=true) to find it. Failures are silent and show up as empty labels or zero frames. If SpringBoard crashes, the fix is restarting com.apple.CoreSimulator.bridge.  
  _source: .devin/skills/ios-simulator-accessibility/SKILL.md:12-60_
- **Permissions**: macOS: the terminal (or whatever runs the tool) needs Accessibility permission, checked with AXIsProcessTrusted. iOS Simulator: needs full Xcode, not just Command Line Tools, plus a booted simulator; DEVELOPER_DIR matters. The README and source don't mention Screen Recording permission (no CGPreflightScreenCaptureAccess or ScreenCaptureKit), even though the macOS window capture uses CGWindowListCreateImage.  
  _source: README.md Permissions; AGENTS.md; packages/accessibility-macos-sys/src/macos/workspace.rs:2-6; grep for CGPreflight/ScreenCaptureKit found nothing_
- **Maturity**: About 104 stars, 4 forks, 112 commits on main; created about 2026-04-30; version 0.1.0. The release config targets GitHub Releases plus a Homebrew tap (DioxusLabs/homebrew-tap), but the README says the release, Homebrew and cargo-install flow is still 'planned' and only lists building from source. crates.io returned 404 for accessibility-core. The repo ships .devin/skills, and recent PRs come from devin/* branches.  
  _source: https://github.com/DioxusLabs/accessibility-cli; dist-workspace.toml; README.md Install; crates.io API 404_
- **Known breakage**: Its own backlog says Xcode 27 / CoreSimulator 1155.4+ will silently break simulator keyboard input: the keystroke events still arrive but produce no text. idb works around this with a separate transport, FBSimulatorDTUHIDTransport. The same backlog notes that --fps doesn't actually throttle capture.  
  _source: docs/SERVE_SIM_BACKLOG.md:1-30_

## Unknowns

- Whether there are tagged GitHub releases or a working Homebrew formula: the GitHub page didn't show releases, and gh api failed with a TLS error inside the sandbox.
- Whether accessibility-core is on crates.io under a different name: only accessibility-core was checked, and it returned 404.
- Whether Devin runs this public repo as-is or a fork with extra changes.
- Whether CGWindowListCreateImage screenshots actually need Screen Recording permission on current macOS (Darwin 25). I didn't run it, and the docs don't say.
- How well the iOS path works on the Xcode version installed here. I didn't build or run it, because that needs Xcode, a booted simulator and Accessibility permission.
- How exactly the --llm and --llm-query text formats look: I only read the JSON types, not the full printer output in output.rs.

## Recommendation

Vendor it: pin commit bf169cf and build the CLI as a separate helper binary. Don't add it as a library dependency or rewrite it in Swift.

1. **Why not a library dependency:** it isn't on crates.io, it's at 0.1.0 with a moving API, and it uses edition 2024 (Rust 1.85+) while macbox declares rust-version 1.80. It would also pull in webrtc, axum and the Windows, Linux and Android crates.

2. **Why not a Swift rewrite:** the hard part is undocumented private-framework behaviour: AXPTranslator tokens, IndigoHID, SimulatorKit paths that move between Xcode versions, and the fixes for SpringBoard crashes. That's recorded in its .devin/skills notes and would cost months to rediscover. A rewrite would also add a second language to a Rust product.

3. **How to vendor:** a git submodule or a tarball under a third_party/ directory outside crates/. Build accessibility-cli with its own toolchain file, then call it as a subprocess with --format json and --platform mac/ios. Map its ElementTree/Element JSON onto a macbox-owned type so future changes on their side stay isolated. Keep the LICENSE-MIT and LICENSE-APACHE notices.

4. **Guard against breakage:** add a macbox-side check that the iOS path still works on each new Xcode release. On Xcode 27 or later, detect the keyboard condition and report it, or type through simctl, WebDriverAgent or the pasteboard instead (macbox-wda already exists).

5. **Separate the permissions:** macOS automation needs the host binary to have Accessibility permission. The iOS Simulator path needs full Xcode and DEVELOPER_DIR.

6. **Later:** once it publishes to crates.io and stabilizes, consider linking accessibility-core directly.
