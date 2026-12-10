//! Optional helper: Dioxus [accessibility-cli] for touch, hardware buttons, text entry and the
//! accessibility tree on the iOS Simulator, which `xcrun simctl` cannot do.
//!
//! accessibility-cli (MIT OR Apache-2.0) is a separate binary that drives the simulator through
//! Apple's private AccessibilityPlatformTranslation / SimulatorKit frameworks. macbox never links
//! it; [`crate::SimctlBackend`] runs it as a subprocess through the same
//! [`CommandRunner`](crate::CommandRunner) as simctl (so it works locally and over SSH), and
//! parses its `--json` output. Every flag below was read from the source at the pinned commit
//! [`AXCLI_PINNED_COMMIT`] (`packages/accessibility-cli/src/lib.rs`), not from a run.
//!
//! | macbox            | accessibility-cli argv (after `--platform ios --udid <U>`) | source (lib.rs) |
//! |-------------------|-------------------------------------------------------------|-----------------|
//! | `ui_tree`         | `--json`                                                    | 1616, 2214-2216, 1346, 790; api/output.rs:71-78 |
//! | `tap`             | `--hid-tap=<x>,<y>`                                         | 1505, 2348 |
//! | `swipe`           | `--hid-swipe=<x1>,<y1>,<x2>,<y2>,<ms>`                      | 1509, 1796-1815, 2361 |
//! | `press_button`    | `--hid-home` / `--hid-lock` / `--hid-siri` / `--hid-side`   | 1512-1525, 2377-2408 |
//! | `type_text`       | `--timeout <ms> --type :focused <text>`                     | 1678-1682, 659-681, 1711 |
//!
//! **No accessibilityIdentifier on iOS.** At the pinned commit the iOS reader always sets
//! `identifier: None` (accessibility-ios-sys `src/macos/reader.rs:312` in `build_element_tree`
//! and `:349` in `build_leaf_element`; accessibility-core `platform/ios_simulator.rs:247` only
//! copies that field). So on this path [`UiNode::identifier`] is always `None`, and lookups
//! such as [`UiNode::find`] must use the label (`title`/`description`) or the value.
//!
//! [accessibility-cli]: https://github.com/DioxusLabs/accessibility-cli

use std::time::Duration;

use macbox_core::{Error, Point, Rect, Result, Swipe, UiNode};
use serde::Deserialize;

/// Environment variable naming the accessibility-cli binary *on the target Mac* (an absolute
/// path, or a command name looked up in the target's `PATH`). `off`, `0`, `false` or `none`
/// disable the helper.
pub const AXCLI_ENV: &str = "MACBOX_AXCLI";

/// Command name looked up in the target's `PATH` when [`AXCLI_ENV`] is unset.
pub const AXCLI_NAME: &str = "accessibility-cli";

/// Upstream repository.
pub const AXCLI_REPO: &str = "https://github.com/DioxusLabs/accessibility-cli";

/// The upstream commit whose CLI flags and JSON shapes this module was written against.
pub const AXCLI_PINNED_COMMIT: &str = "bf169cfc76e3ef0d1ea7a0d9875db0bfeb42475f";

/// How to build/install the helper; appended to `Unsupported` errors when it is absent.
pub const AXCLI_INSTALL_HINT: &str = "Optional helper: on the Mac that runs the simulator (full Xcode; Rust 1.85+, the crate \
is edition 2024), build Dioxus accessibility-cli (MIT OR Apache-2.0) per its README at the pinned commit: `git clone \
https://github.com/DioxusLabs/accessibility-cli && cd accessibility-cli && git checkout \
bf169cfc76e3ef0d1ea7a0d9875db0bfeb42475f && cargo install --path packages/accessibility-cli`, then make sure \
accessibility-cli is on that Mac's PATH or set MACBOX_AXCLI=<absolute path on that Mac> (e.g. ~/.cargo/bin/accessibility-cli \
expanded).";

/// Timeout for one `--json` tree dump.
pub(crate) const TREE_TIMEOUT: Duration = Duration::from_secs(60);
/// Timeout for a HID tap/swipe/button.
pub(crate) const INPUT_TIMEOUT: Duration = Duration::from_secs(30);
/// accessibility-cli's own polling timeout for `--type` (its default is 30000 ms, lib.rs:1711).
/// Must be > 0: with `--timeout 0` a selector that matches nothing prints a message and exits 0
/// (lib.rs:1353-1357), which would look like success.
pub(crate) const TYPE_POLL_MS: u64 = 5_000;
/// Runner timeout for `--type`: the CLI's own polling window plus start-up slack.
pub(crate) const TYPE_TIMEOUT: Duration = Duration::from_secs(TYPE_POLL_MS / 1000 + 30);
/// Selector for the element with accessibility focus (`:focused`, accessibility/query.rs:7).
pub(crate) const FOCUSED_SELECTOR: &str = ":focused";

/// Whether and where to find the accessibility-cli helper.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AxCliSetting {
    /// Never use it: interaction stays [`Error::Unsupported`] and no probe command is run.
    #[default]
    Off,
    /// Look for [`AXCLI_NAME`] in the target's `PATH`.
    Auto,
    /// Use this binary (absolute path or command name) on the target.
    Path(String),
}

impl AxCliSetting {
    /// From [`AXCLI_ENV`] in this process: unset or empty means [`AxCliSetting::Auto`];
    /// `off`/`0`/`false`/`none` mean [`AxCliSetting::Off`]; anything else is a
    /// [`AxCliSetting::Path`] on the target Mac.
    pub fn from_env() -> Self {
        Self::parse(std::env::var(AXCLI_ENV).ok().as_deref())
    }

    /// Interpret a value of [`AXCLI_ENV`] (see [`AxCliSetting::from_env`]).
    pub fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            None | Some("") => AxCliSetting::Auto,
            Some(v) if ["off", "0", "false", "none"].contains(&v.to_ascii_lowercase().as_str()) => {
                AxCliSetting::Off
            }
            Some(v) => AxCliSetting::Path(v.to_string()),
        }
    }

    /// The name/path to probe for, if enabled.
    pub(crate) fn candidate(&self) -> Option<&str> {
        match self {
            AxCliSetting::Off => None,
            AxCliSetting::Auto => Some(AXCLI_NAME),
            AxCliSetting::Path(p) => Some(p),
        }
    }
}

/// `sh -c` script run as `sh -c SCRIPT sh <candidate>` on the target: print the resolved path
/// of an executable `<candidate>` (a path, or a name in `PATH`) and exit 0, else exit 1.
pub(crate) const PROBE_SCRIPT: &str = r#"p=$(command -v -- "$1" 2>/dev/null) || exit 1
case $p in /*) ;; *) exit 1 ;; esac
[ -f "$p" ] && [ -x "$p" ] || exit 1
printf '%s\n' "$p""#;

/// argv of the discovery probe.
pub(crate) fn probe_argv(candidate: &str) -> Vec<String> {
    vec![
        "sh".into(),
        "-c".into(),
        PROBE_SCRIPT.into(),
        "sh".into(),
        candidate.into(),
    ]
}

/// The resolved path from the probe's stdout (first non-empty absolute line), if any. Empty
/// output means "not found", even with exit status 0.
pub(crate) fn parse_probe(stdout: &str) -> Option<String> {
    stdout
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .filter(|l| l.starts_with('/'))
        .map(str::to_string)
}

fn base(bin: &str, udid: &str) -> Vec<String> {
    vec![
        bin.into(),
        "--platform".into(),
        "ios".into(),
        "--udid".into(),
        udid.into(),
    ]
}

/// Format a coordinate for clap's `parse_coords` (`f64::from_str`): finite, no exponent.
fn coord(v: f64) -> Result<String> {
    if !v.is_finite() {
        return Err(Error::Config(format!("coordinate {v} is not finite")));
    }
    // Rust's Display for f64 never uses exponent notation and round-trips.
    Ok(format!("{v}"))
}

/// `<bin> --platform ios --udid <U> --json`: the full accessibility tree as an `ElementTree`.
/// `--json` (not `--format json`) is used because the iOS arm prints a
/// `Connected to simulator: <udid>` banner to stdout unless `--json`/`--llm` is set
/// (lib.rs:2214-2216).
pub(crate) fn tree_argv(bin: &str, udid: &str) -> Vec<String> {
    let mut v = base(bin, udid);
    v.push("--json".into());
    v
}

/// `... --hid-tap=<x>,<y>` (points). The `=` form keeps a negative coordinate from being read
/// as a flag.
pub(crate) fn tap_argv(bin: &str, udid: &str, at: Point) -> Result<Vec<String>> {
    let mut v = base(bin, udid);
    v.push(format!("--hid-tap={},{}", coord(at.x)?, coord(at.y)?));
    Ok(v)
}

/// `... --hid-swipe=<x1>,<y1>,<x2>,<y2>,<duration_ms>`. A non-finite or non-positive
/// duration uses the CLI's own default of 300 ms (lib.rs:1810).
pub(crate) fn swipe_argv(bin: &str, udid: &str, s: &Swipe) -> Result<Vec<String>> {
    let ms = if s.duration.is_finite() && s.duration > 0.0 {
        ((s.duration * 1000.0).round() as u64).max(1)
    } else {
        300
    };
    let mut v = base(bin, udid);
    v.push(format!(
        "--hid-swipe={},{},{},{},{ms}",
        coord(s.from.x)?,
        coord(s.from.y)?,
        coord(s.to.x)?,
        coord(s.to.y)?
    ));
    Ok(v)
}

/// The `--hid-*` flag for a hardware button name, if accessibility-cli has one. It exposes
/// Home, Lock, Siri and Side only (`HIDArgs`, lib.rs:1511-1525); volume buttons are absent.
pub(crate) fn button_flag(button: &str) -> Option<&'static str> {
    match button
        .trim()
        .to_ascii_lowercase()
        .replace('_', "-")
        .as_str()
    {
        "home" => Some("--hid-home"),
        "lock" | "power" => Some("--hid-lock"),
        "siri" => Some("--hid-siri"),
        "side" | "side-button" | "sidebutton" => Some("--hid-side"),
        _ => None,
    }
}

/// `... --hid-<button>`.
pub(crate) fn button_argv(bin: &str, udid: &str, flag: &str) -> Vec<String> {
    let mut v = base(bin, udid);
    v.push(flag.into());
    v
}

/// `... --timeout <ms> --type :focused <text>`: sets the accessibility value of the focused
/// element (`setAccessibilityValue:`), replacing its contents. Text starting with `-` is
/// refused: `--type` takes two values (`num_args = 2`) without `allow_hyphen_values`, and how
/// clap treats such a value there is unverified.
pub(crate) fn type_argv(bin: &str, udid: &str, text: &str) -> Result<Vec<String>> {
    if text.starts_with('-') {
        return Err(Error::Config(format!(
            "type_text: accessibility-cli's `--type <selector> <text>` may parse text starting with '-' as a flag; \
             refusing {text:?}"
        )));
    }
    let mut v = base(bin, udid);
    v.extend([
        "--timeout".into(),
        TYPE_POLL_MS.to_string(),
        "--type".into(),
        FOCUSED_SELECTOR.into(),
        text.into(),
    ]);
    Ok(v)
}

/// `--type` prints `Set value on [<id>] to "<text>"` on success (lib.rs:673).
pub(crate) fn type_succeeded(stdout: &str) -> bool {
    stdout.contains("Set value on [")
}

// ---- JSON: mirrors of accessibility-core's serde shapes (accessibility/types.rs) ----

/// `ElementTree` (types.rs:270-288). Only the root is used.
#[derive(Debug, Deserialize)]
struct AxTree {
    root: AxElement,
}

/// `Element` (types.rs:124-189). `role` is an accesskit 0.22 `Role`, serialized camelCase
/// (`"button"`, `"textInput"`); `bounds` is a euclid 0.22 `Rect<f64>`, serialized as
/// `{"origin":[x,y],"size":[w,h]}`. Unused fields (`id`, `url`, `help`, `actions`, ...) are
/// ignored.
#[derive(Debug, Deserialize)]
struct AxElement {
    role: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    identifier: Option<String>,
    #[serde(default)]
    bounds: Option<AxRect>,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    children: Vec<AxElement>,
}

#[derive(Debug, Deserialize)]
struct AxRect {
    origin: (f64, f64),
    size: (f64, f64),
}

fn yes() -> bool {
    true
}

/// Parse `accessibility-cli --json` stdout into a [`UiNode`] tree. Anything before the first
/// `{` (e.g. a `Connected to simulator:` banner) is skipped.
pub fn parse_tree_json(stdout: &str) -> Result<UiNode> {
    let start = stdout.find('{').ok_or_else(|| {
        Error::protocol(format!(
            "accessibility-cli printed no JSON tree: {}",
            crate::runner::truncate(stdout.trim(), 500)
        ))
    })?;
    let mut de = serde_json::Deserializer::from_str(&stdout[start..]);
    let tree = AxTree::deserialize(&mut de)
        .map_err(|e| Error::protocol(format!("accessibility-cli JSON: {e}")))?;
    Ok(to_node(tree.root))
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.trim().is_empty())
}

fn to_node(e: AxElement) -> UiNode {
    let frame = e
        .bounds
        .as_ref()
        .map(|b| Rect {
            x: b.origin.0,
            y: b.origin.1,
            width: b.size.0,
            height: b.size.1,
        })
        .unwrap_or_default();
    // The iOS tree reports failures as zero frames (see docs/research/accessibility-cli.md), so
    // an absent or empty frame is "not visible".
    let visible = frame.width > 0.0 && frame.height > 0.0;
    let label = non_empty(e.title).or_else(|| non_empty(e.description));
    UiNode {
        role: role_name(&e.role),
        label,
        identifier: non_empty(e.identifier),
        value: e.value,
        frame,
        enabled: e.enabled,
        visible,
        children: e.children.into_iter().map(to_node).collect(),
    }
}

/// accesskit role (camelCase) -> the XCUIElementType-style names macbox uses elsewhere (WDA
/// backend). The table inverts accessibility-ios-sys `map_ax_role_ios`/`map_ax_role`
/// (macos/common.rs:177-230); other roles pass through in PascalCase.
pub(crate) fn role_name(role: &str) -> String {
    let mapped = match role {
        "textInput" | "searchInput" => "TextField",
        "multilineTextInput" => "TextView",
        "label" | "textRun" => "StaticText",
        "tabList" => "TabBar",
        "navigation" => "NavigationBar",
        "listBox" => "Picker",
        "dialog" => "Alert",
        "document" | "webView" => "WebView",
        "unknown" | "" => "Other",
        other => {
            let mut c = other.chars();
            return match c.next() {
                Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
                None => "Other".into(),
            };
        }
    };
    mapped.to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Shaped like `serde_json::to_string_pretty(&ElementTree)` for a simple iOS app: field
    /// names and encodings from accessibility-core types.rs; `id` is a slotmap key
    /// (`{"idx","version"}`); `checked`/`native_id` are absent because the iOS mapper sets
    /// them to `None`; empty `Option`s and `Vec`s are omitted (`skip_serializing_if`).
    /// `identifier` is absent too: the iOS reader always sets it to `None`
    /// (accessibility-ios-sys `src/macos/reader.rs:312`, `:349`), so a real iOS tree never
    /// carries an accessibilityIdentifier.
    pub(crate) const TREE_JSON: &str = r#"{
  "version": 1,
  "root": {
    "id": { "idx": 1, "version": 1 },
    "role": "application",
    "title": "Counter",
    "bounds": { "origin": [0.0, 0.0], "size": [402.0, 874.0] },
    "enabled": true,
    "focused": false,
    "children": [
      {
        "id": { "idx": 2, "version": 1 },
        "role": "label",
        "title": "Count: 0",
        "bounds": { "origin": [151.0, 420.0], "size": [100.0, 21.0] },
        "enabled": true,
        "focused": false
      },
      {
        "id": { "idx": 3, "version": 1 },
        "role": "button",
        "title": "Increment",
        "bounds": { "origin": [151.5, 460.0], "size": [99.0, 44.0] },
        "enabled": true,
        "focused": false,
        "actions": ["AXPress"]
      },
      {
        "id": { "idx": 4, "version": 1 },
        "role": "textInput",
        "description": "Name",
        "value": "",
        "bounds": { "origin": [20.0, 520.0], "size": [362.0, 34.0] },
        "enabled": true,
        "focused": true
      },
      {
        "id": { "idx": 5, "version": 1 },
        "role": "unknown",
        "enabled": false,
        "focused": false
      }
    ]
  },
  "element_count": 5
}"#;

    #[test]
    fn parses_real_shaped_tree() {
        let n = parse_tree_json(TREE_JSON).unwrap();
        assert_eq!(n.role, "Application");
        assert_eq!(n.label.as_deref(), Some("Counter"));
        assert_eq!(n.count(), 5);
        let label = &n.children[0];
        assert_eq!(label.role, "StaticText");
        assert_eq!(label.label.as_deref(), Some("Count: 0"));
        // Found by label: the iOS tree has no accessibilityIdentifier.
        let btn = n.find("Increment").unwrap();
        assert_eq!(btn.role, "Button");
        assert_eq!(btn.identifier, None);
        assert!(
            n.find("increment").is_none(),
            "find is exact; no identifier to match"
        );
        fn no_ids(n: &UiNode) -> bool {
            n.identifier.is_none() && n.children.iter().all(no_ids)
        }
        assert!(no_ids(&n), "iOS-shaped input never yields an identifier");
        assert_eq!(btn.label.as_deref(), Some("Increment"));
        assert_eq!(
            btn.frame,
            Rect {
                x: 151.5,
                y: 460.0,
                width: 99.0,
                height: 44.0
            }
        );
        assert_eq!(btn.frame.center(), Point { x: 201.0, y: 482.0 });
        assert!(btn.visible && btn.enabled);
        let field = &n.children[2];
        assert_eq!(field.role, "TextField");
        assert_eq!(field.label.as_deref(), Some("Name"), "description fallback");
        assert_eq!(field.value.as_deref(), Some(""));
        let other = &n.children[3];
        assert_eq!(other.role, "Other");
        assert!(!other.enabled && !other.visible);
        assert_eq!(other.frame, Rect::default());
    }

    /// Not produced by accessibility-cli on iOS at the pinned commit (see the module docs), but
    /// if a tree does carry `identifier` (another platform, or a later upstream), it is kept
    /// and blank values are dropped.
    #[test]
    fn identifier_is_copied_when_present() {
        let json = r#"{"version":1,"root":{"id":{"idx":1,"version":1},"role":"window","children":[
            {"id":{"idx":2,"version":1},"role":"button","title":"Go","identifier":"go-button"},
            {"id":{"idx":3,"version":1},"role":"button","title":"Blank","identifier":"  "}]},"element_count":3}"#;
        let n = parse_tree_json(json).unwrap();
        assert_eq!(n.children[0].identifier.as_deref(), Some("go-button"));
        assert_eq!(n.find("go-button").unwrap().label.as_deref(), Some("Go"));
        assert_eq!(n.children[1].identifier, None);
    }

    #[test]
    fn skips_banner_and_rejects_non_json() {
        let with_banner = format!("Connected to simulator: ABC\n{TREE_JSON}\n");
        assert_eq!(parse_tree_json(&with_banner).unwrap().count(), 5);
        assert!(matches!(
            parse_tree_json("No matches found\n"),
            Err(Error::Protocol(_))
        ));
        assert!(matches!(
            parse_tree_json("{\"version\":1}"),
            Err(Error::Protocol(_))
        ));
    }

    #[test]
    fn roles() {
        for (a, w) in [
            ("button", "Button"),
            ("textInput", "TextField"),
            ("searchInput", "TextField"),
            ("multilineTextInput", "TextView"),
            ("textRun", "StaticText"),
            ("switch", "Switch"),
            ("scrollView", "ScrollView"),
            ("tabList", "TabBar"),
            ("navigation", "NavigationBar"),
            ("window", "Window"),
            ("unknown", "Other"),
        ] {
            assert_eq!(role_name(a), w, "{a}");
        }
    }

    #[test]
    fn setting_parse() {
        assert_eq!(AxCliSetting::parse(None), AxCliSetting::Auto);
        assert_eq!(AxCliSetting::parse(Some(" ")), AxCliSetting::Auto);
        for off in ["off", "0", "FALSE", "none"] {
            assert_eq!(AxCliSetting::parse(Some(off)), AxCliSetting::Off);
        }
        assert_eq!(
            AxCliSetting::parse(Some("/opt/axcli/accessibility-cli")),
            AxCliSetting::Path("/opt/axcli/accessibility-cli".into())
        );
        assert_eq!(AxCliSetting::Off.candidate(), None);
        assert_eq!(AxCliSetting::Auto.candidate(), Some(AXCLI_NAME));
    }

    #[test]
    fn probe_output() {
        assert_eq!(parse_probe(""), None);
        assert_eq!(parse_probe("\n"), None);
        assert_eq!(parse_probe("accessibility-cli\n"), None);
        assert_eq!(
            parse_probe("/opt/homebrew/bin/accessibility-cli\n"),
            Some("/opt/homebrew/bin/accessibility-cli".into())
        );
    }

    #[tokio::test]
    async fn probe_script_runs_in_real_sh() {
        use crate::runner::{CommandRunner, LocalRunner};
        let t = Duration::from_secs(10);
        let out = LocalRunner.run(&probe_argv("sh"), None, t).await.unwrap();
        assert!(out.success());
        assert!(parse_probe(&out.stdout_str()).unwrap().ends_with("/sh"));
        let out = LocalRunner
            .run(&probe_argv("macbox-no-such-binary-xyz"), None, t)
            .await
            .unwrap();
        assert!(!out.success());
        assert_eq!(parse_probe(&out.stdout_str()), None);
        // A non-executable file is refused.
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("plain");
        std::fs::write(&f, "x").unwrap();
        let out = LocalRunner
            .run(&probe_argv(f.to_str().unwrap()), None, t)
            .await
            .unwrap();
        assert!(!out.success());
    }

    #[test]
    fn argv_shapes() {
        let b = "/x/accessibility-cli";
        assert_eq!(
            tap_argv(b, "U", Point { x: -1.5, y: 20.0 }).unwrap()[5],
            "--hid-tap=-1.5,20"
        );
        assert!(tap_argv(
            b,
            "U",
            Point {
                x: f64::NAN,
                y: 0.0
            }
        )
        .is_err());
        let s = |d| Swipe {
            from: Point { x: 1.0, y: 2.0 },
            to: Point { x: 3.0, y: 4.0 },
            duration: d,
        };
        assert_eq!(
            swipe_argv(b, "U", &s(0.25)).unwrap()[5],
            "--hid-swipe=1,2,3,4,250"
        );
        assert_eq!(
            swipe_argv(b, "U", &s(0.0)).unwrap()[5],
            "--hid-swipe=1,2,3,4,300"
        );
        assert_eq!(button_flag("Home"), Some("--hid-home"));
        assert_eq!(button_flag("power"), Some("--hid-lock"));
        assert_eq!(button_flag("side_button"), Some("--hid-side"));
        assert_eq!(button_flag("volume-up"), None);
        assert!(type_argv(b, "U", "-5").is_err());
        assert!(type_succeeded("Set value on [4294967298] to \"hi\"\n"));
        assert!(!type_succeeded("No element found for: :focused\n"));
    }
}
