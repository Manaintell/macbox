# macbox-remote

A `DeviceBackend` for the iOS Simulator that runs `xcrun simctl`, either on this Mac
(`SimctlBackend::local`) or on a shared remote Mac over SSH (`SimctlBackend::ssh`, configured by
`macbox_core::RemoteConfig`). Every command goes through one `CommandRunner` (`LocalRunner`,
`SshRunner`, or `MockRunner` in tests).

simctl handles boot, status, install (.app / .ipa), launch, terminate, screenshot, logs and
shutdown. It has no touch, keyboard, hardware-button or accessibility-tree commands. Those five
operations use an optional helper, described below.

## Optional helper: accessibility-cli (tap, swipe, type, buttons, UI tree)

[accessibility-cli](https://github.com/DioxusLabs/accessibility-cli) from Dioxus Labs (MIT OR
Apache-2.0) reads the iOS Simulator's accessibility tree and injects touches and hardware-button
presses through Apple's private AccessibilityPlatformTranslation and SimulatorKit frameworks.
macbox doesn't link or ship it. When it's installed on the Mac that runs the simulator,
`SimctlBackend` runs it as a subprocess through the same runner as simctl, so it works locally
and over SSH. Background and caveats: `docs/research/accessibility-cli.md`.

### Mapping

The flags below were read from `packages/accessibility-cli/src/lib.rs` at the pinned commit
`bf169cfc76e3ef0d1ea7a0d9875db0bfeb42475f`. Every command starts with
`accessibility-cli --platform ios --udid <UDID>`.

| macbox operation | accessibility-cli arguments | Notes |
|---|---|---|
| `ui_tree` | `--json` | Prints an `ElementTree`. Uses `--json` rather than `--format json`: without `--json`/`--llm`, the iOS path first prints a `Connected to simulator: …` line to stdout (lib.rs:2214-2216). The parser also skips anything before the first `{`. |
| `tap(x, y)` | `--hid-tap=<x>,<y>` | HID touch, in points. The `=` form stops a negative value from being read as a flag. |
| `swipe` | `--hid-swipe=<x1>,<y1>,<x2>,<y2>,<ms>` | Duration in seconds becomes ms. Zero or invalid uses the CLI default of 300 ms. |
| `press_button` | `home` → `--hid-home`, `lock`/`power` → `--hid-lock`, `siri` → `--hid-siri`, `side` → `--hid-side` | The CLI has no volume buttons, so other names stay `Unsupported` and run nothing. |
| `type_text(t)` | `--timeout 5000 --type :focused <t>` | See "Text entry" below. |

`ElementTree.root` (accessibility-core `types.rs`) maps to `macbox_core::UiNode` like this:

- **`role`:** accesskit 0.22 `Role`, serialized in camelCase (for example `"button"` or `"textInput"`). It's translated to the XCUIElementType-style names the WDA backend uses: `textInput`/`searchInput` → `TextField`, `multilineTextInput` → `TextView`, `label`/`textRun` → `StaticText`, `tabList` → `TabBar`, `navigation` → `NavigationBar`, `listBox` → `Picker`, `dialog` → `Alert`, `document`/`webView` → `WebView`, `unknown` → `Other`. Any other role is passed through in PascalCase (`button` → `Button`).
- **`label`:** `title`, or `description` if the title is empty.
- **`value`, `enabled`:** copied directly.
- **`identifier`:** copied when present, but **always `None` on iOS** at the pinned commit. The iOS reader sets `identifier: None` for every element (accessibility-ios-sys `src/macos/reader.rs:312` and `:349`), so accessibility-cli does not report `accessibilityIdentifier`. Look elements up by label (`title`/`description`) or value instead.
- **`frame`:** from `bounds`, a euclid `Rect` serialized as `{"origin":[x,y],"size":[w,h]}`. A missing bounds becomes a zero frame.
- **`visible`:** true only when the frame has non-zero width and height. Failed reads in the simulator's accessibility layer show up as zero frames.

Other fields (`id`, `url`, `help`, `actions`, …) are ignored.

### Text entry

`--type` on iOS calls `setAccessibilityValue:` on the matched element
(accessibility-ios-sys `macos/reader/actions.rs:271`). It **replaces** the field's value rather
than typing keystrokes, so no keyboard events, autocorrect or per-key delegate callbacks happen.
The target is the CSS-like selector `:focused`, which on iOS reflects `isAccessibilityFocused`
(`macos/reader.rs:461`). Whether that matches the first-responder text field in every app is
**unverified**.

`--key` isn't used: iOS doesn't override `supports_keystroke`, which defaults to `false`
(accessibility-core `accessibility/mod.rs:227`).

A positive `--timeout` is required. With `--timeout 0`, a selector that matches nothing prints
`No element found for: …` and exits 0 (lib.rs:1353-1357). macbox also requires the
`Set value on [` success line (lib.rs:673); without it the call fails.

Text that starts with `-` is refused. `--type` takes two values without `allow_hyphen_values`,
and how clap parses such a value there is unverified.

### Xcode 27 keyboard caveat

accessibility-cli's own backlog (`docs/SERVE_SIM_BACKLOG.md`) says that on Xcode 27 /
CoreSimulator 1155.4+, an active `dtuhidd` disconnects the legacy `ExternalKeyboardService`.
Simulator keyboard (Indigo HID key) events are still delivered but **silently produce no
text**. macbox's `type_text` uses the accessibility value path above, not HID keys, so this
caveat shouldn't apply directly. That hasn't been tested on Xcode 27. If text entry fails
there, use WebDriverAgent (macbox-wda) or the pasteboard.

### Configuration

Set `MACBOX_AXCLI` in the environment of the macbox process:

| `MACBOX_AXCLI` | Behaviour |
|---|---|
| unset or empty | Look for `accessibility-cli` in the target's `PATH`. |
| `/abs/path/accessibility-cli` (or a command name) | Use that binary **on the target Mac**. Over SSH this is a path on the remote Mac. |
| `off`, `0`, `false`, `none` | Disabled. The five operations return `Unsupported` without running anything. |

- **Who reads it:** `SimctlBackend::local` and `SimctlBackend::ssh` read the variable. `SimctlBackend::with_runner` starts with the helper `Off`; call `.with_axcli(AxCliSetting::…)` to change that.
- **Discovery:** runs `sh -c 'command -v -- "$1"; …' sh <candidate>` through the runner. It accepts only an absolute path to an executable regular file.
- **Caching:** a found path is cached for the life of the backend. A miss isn't cached, so installing the helper later takes effect without a restart. If the probe can't run at all (for example SSH is down), that's an error, not `Unsupported`.
- **SSH and `PATH`:** non-interactive SSH sessions get a minimal `PATH` (often without `/opt/homebrew/bin` or `~/.cargo/bin`). On a remote Mac, set `MACBOX_AXCLI` to an absolute path.
- **When the helper is missing:** the operations return `Error::Unsupported` with an install hint and a pointer to WebDriverAgent.

### Install (on the Mac that runs the simulator)

You need full Xcode (not just the Command Line Tools), a booted simulator, and Rust 1.85+
(accessibility-cli uses edition 2024; it has no rust-toolchain file). The build command is
the one in upstream's README Install section.

```sh
git clone https://github.com/DioxusLabs/accessibility-cli
cd accessibility-cli
git checkout bf169cfc76e3ef0d1ea7a0d9875db0bfeb42475f
cargo install --path packages/accessibility-cli   # upstream README's "Build from source"
# installs to ~/.cargo/bin; over SSH that is usually not on PATH, so:
export MACBOX_AXCLI="/Users/<user>/.cargo/bin/accessibility-cli"   # path on the simulator Mac
```

Keep the upstream LICENSE-MIT / LICENSE-APACHE notices if you redistribute the binary.

### Status

The integration is covered by `MockRunner` tests (exact argv, timeouts, error paths) and by
JSON fixtures shaped from the accessibility-core / accesskit / euclid / slotmap serde
definitions. The discovery probe script is also run against a real `/bin/sh`. Nothing has been
run against a real simulator: this was written on a machine without Xcode. The first real run
should check the tree JSON shape, the HID coordinate space, and `:focused` text entry.
