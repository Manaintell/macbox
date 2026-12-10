//! Pure helpers shared by the tool handlers: error → tool-result mapping, UI-tree pruning,
//! log formatting and artifact inference. Everything here is synchronous and unit tested.

use std::path::{Path, PathBuf};

use macbox_core::{Error, LogLine, Platform, Rect, UiNode};
use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::{json, Map, Value};

/// Turn a [`macbox_core::Error`] into a tool-level error result (`isError: true`) whose text
/// tells an AI agent what went wrong *and* what to try next.
pub fn error_result(op: &str, err: &Error) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(error_message(op, err))])
}

/// The text used by [`error_result`]: `"<op> failed: <error>\nHint: <hint>"`.
pub fn error_message(op: &str, err: &Error) -> String {
    format!("{op} failed: {err}\nHint: {}", hint(op, err))
}

fn hint(op: &str, err: &Error) -> &'static str {
    match err {
        Error::ToolMissing { .. } => {
            "a required host tool is missing. Call the `doctor` tool to see every missing tool and how to install it."
        }
        Error::Process { .. } if op == "build" => {
            "the build command failed; read the compiler output above, fix the project, then call `build` again."
        }
        Error::Process { .. } => "an external command failed; read its stderr above. `doctor` checks the toolchain.",
        Error::Timeout(..) if matches!(op, "build" | "sign" | "notarize") => {
            "this host-side step exceeded its time limit; it is not a device problem. Check the project \
             (a smaller target or a warm build cache helps) and the toolchain with `doctor`, then retry."
        }
        Error::Timeout(..) if op == "doctor" => {
            "the toolchain checks timed out; a host tool may be hanging. Retry, or run `macbox doctor` in a shell."
        }
        Error::Timeout(..) => {
            "the operation timed out. The device may still be booting or busy: call `status`, wait, then retry."
        }
        Error::Config(_) => "check the arguments and macbox.toml (`doctor` prints the effective setup).",
        Error::Protocol(_) => {
            "the device agent did not answer correctly. Call `status`; if the device is not ready call `boot`, then retry."
        }
        Error::Unsupported { .. } if matches!(op, "ui_tree" | "tap_element" | "type_text") => {
            "this needs WebDriverAgent, which this backend does not have (on vphone set `wda_port` under \
             [vphone] in macbox.toml and run WDA in the guest). Meanwhile use `screenshot` and `tap` / `swipe` \
             with device-point coordinates: screenshot pixels divided by the screen scale (usually 3)."
        }
        Error::Unsupported { .. } => {
            "this backend cannot do that. Try an alternative (e.g. `tap` with device-point coordinates, \
             i.e. screenshot pixels divided by the screen scale (usually 3), instead of `tap_element`)."
        }
        Error::NotFound(_) if op == "wait_for" => {
            "the element did not reach the expected state in time. Check the on-screen labels listed above, \
             raise timeout_ms if the app is slow, or call `observe` to see the screen."
        }
        Error::NotFound(_) if op == "tap_element" => {
            "no element has that text. Call `ui_tree` to see the exact labels, or `screenshot` and `tap` by coordinates."
        }
        Error::NotFound(_) => "check that the path / bundle id / element exists (paths are on the machine running macbox).",
        Error::Io(_) => "a local I/O error occurred; check the path and permissions.",
        Error::Json(_) => "the device returned malformed data; retry, and call `status` if it persists.",
    }
}

/// Plain-text success result.
pub fn text_result(text: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(text)])
}

/// Reject NaN / infinite / negative coordinates before they reach a device agent.
pub fn check_coord(name: &str, v: f64) -> Result<f64, Error> {
    if !v.is_finite() || v < 0.0 {
        return Err(Error::Config(format!(
            "{name} must be a finite, non-negative number of device points (got {v})"
        )));
    }
    Ok(v)
}

/// Reject an empty (or whitespace-only) required string argument.
pub fn non_empty<'a>(name: &str, v: &'a str) -> Result<&'a str, Error> {
    let t = v.trim();
    if t.is_empty() {
        return Err(Error::Config(format!("`{name}` must not be empty")));
    }
    Ok(t)
}

/// Round to one decimal place so coordinates stay short in JSON.
fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn frame_json(f: &Rect) -> Value {
    json!([r1(f.x), r1(f.y), r1(f.width), r1(f.height)])
}

fn has_text(n: &UiNode) -> bool {
    [&n.label, &n.identifier, &n.value]
        .iter()
        .any(|o| o.as_deref().is_some_and(|s| !s.trim().is_empty()))
}

/// Counters reported alongside a pruned tree.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PruneStats {
    /// Nodes emitted in the JSON.
    pub shown: usize,
    /// Nodes cut off because they were deeper than `max_depth`.
    pub truncated: usize,
    /// Nodes dropped because neither they nor any descendant is visible.
    pub hidden: usize,
}

/// True if `n` or any descendant reports `visible`.
pub fn any_visible(n: &UiNode) -> bool {
    n.visible || n.children.iter().any(any_visible)
}

/// Convert a [`UiNode`] tree into compact JSON for an agent:
///
/// - subtrees in which no node is visible are dropped (an invisible container with visible
///   descendants is kept and marked `"visible": false`);
/// - unlabeled wrappers with exactly one child are collapsed into that child;
/// - nodes deeper than `max_depth` are replaced by a `"truncated": <descendant count>` marker;
/// - frames become `[x, y, width, height]` in device points and labeled nodes get a
///   `center` `[x, y]` that can be passed straight to `tap`.
///
/// If nothing at all is visible (e.g. a backend that does not report visibility), the whole
/// tree is returned unfiltered instead and `hidden` is 0.
pub fn prune_tree(root: &UiNode, max_depth: usize) -> (Value, PruneStats) {
    let show_hidden = !any_visible(root);
    let mut stats = PruneStats::default();
    let v = prune_node(root, 0, max_depth, show_hidden, &mut stats);
    (v.unwrap_or(Value::Null), stats)
}

fn prune_node(
    node: &UiNode,
    depth: usize,
    max_depth: usize,
    show_hidden: bool,
    st: &mut PruneStats,
) -> Option<Value> {
    if !show_hidden && !any_visible(node) {
        st.hidden += node.count();
        return None;
    }
    // Collapse unlabeled single-child wrappers (very common in WDA "Other" chains).
    let mut node = node;
    while depth > 0
        && !has_text(node)
        && node.children.len() == 1
        && (show_hidden || any_visible(&node.children[0]))
    {
        node = &node.children[0];
    }
    st.shown += 1;
    let mut m = Map::new();
    m.insert("role".into(), Value::String(node.role.clone()));
    for (k, v) in [
        ("label", &node.label),
        ("identifier", &node.identifier),
        ("value", &node.value),
    ] {
        if let Some(s) = v.as_deref().filter(|s| !s.is_empty()) {
            m.insert(k.into(), Value::String(s.to_string()));
        }
    }
    m.insert("frame".into(), frame_json(&node.frame));
    if has_text(node) && node.frame.width > 0.0 && node.frame.height > 0.0 {
        let c = node.frame.center();
        m.insert("center".into(), json!([r1(c.x), r1(c.y)]));
    }
    if !node.enabled {
        m.insert("enabled".into(), Value::Bool(false));
    }
    if !node.visible && !show_hidden {
        m.insert("visible".into(), Value::Bool(false));
    }
    if !node.children.is_empty() {
        if depth >= max_depth {
            let n: usize = node.children.iter().map(UiNode::count).sum();
            st.truncated += n;
            m.insert("truncated".into(), json!(n));
        } else {
            let kids: Vec<Value> = node
                .children
                .iter()
                .filter_map(|c| prune_node(c, depth + 1, max_depth, show_hidden, st))
                .collect();
            if !kids.is_empty() {
                m.insert("children".into(), Value::Array(kids));
            }
        }
    }
    Some(Value::Object(m))
}

/// Find the element an agent most likely means by `text`:
/// 1. the first visible node (DFS) whose label / identifier / value equals `text`;
/// 2. otherwise the first visible non-root node whose label / identifier / value contains
///    `text` case-insensitively (the root is skipped so a substring of the app name does not
///    tap the middle of the screen);
/// 3. otherwise any exact match, visible or not ([`UiNode::find`]).
pub fn find_element<'a>(root: &'a UiNode, text: &str) -> Option<&'a UiNode> {
    fn walk<'a>(
        n: &'a UiNode,
        skip_self: bool,
        pred: &dyn Fn(&UiNode) -> bool,
    ) -> Option<&'a UiNode> {
        if !skip_self && n.visible && pred(n) {
            return Some(n);
        }
        n.children.iter().find_map(|c| walk(c, false, pred))
    }
    let exact = |n: &UiNode| {
        [&n.label, &n.identifier, &n.value]
            .iter()
            .any(|o| o.as_deref() == Some(text))
    };
    if let Some(hit) = walk(root, false, &exact) {
        return Some(hit);
    }
    let needle = text.to_lowercase();
    let fuzzy = |n: &UiNode| {
        [&n.label, &n.identifier, &n.value].iter().any(|o| {
            o.as_deref()
                .is_some_and(|s| s.to_lowercase().contains(&needle))
        })
    };
    walk(root, true, &fuzzy).or_else(|| root.find(text))
}

/// Up to `max` distinct visible labels / identifiers in DFS order, for "did you mean" messages.
pub fn candidate_labels(root: &UiNode, max: usize) -> Vec<String> {
    fn walk(n: &UiNode, out: &mut Vec<String>, max: usize) {
        if out.len() >= max {
            return;
        }
        if n.visible {
            for s in [&n.label, &n.identifier].into_iter().flatten() {
                let s = s.trim();
                if !s.is_empty() && out.len() < max && !out.iter().any(|o| o == s) {
                    out.push(s.to_string());
                }
            }
        }
        for c in &n.children {
            walk(c, out, max);
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out, max);
    out
}

/// One log line per row: `timestamp [level] process: message` (missing parts omitted).
pub fn format_logs(lines: &[LogLine]) -> String {
    let mut s = String::new();
    for l in lines {
        if let Some(t) = &l.timestamp {
            s.push_str(t);
            s.push(' ');
        }
        if let Some(lv) = &l.level {
            s.push('[');
            s.push_str(lv);
            s.push_str("] ");
        }
        if let Some(p) = &l.process {
            s.push_str(p);
            s.push_str(": ");
        }
        s.push_str(&l.message);
        s.push('\n');
    }
    s
}

/// Guess the platform of an artifact on disk from its layout:
/// `.ipa` → iOS; `.app` with `Contents/MacOS` → macOS; other `.app` (flat bundle) → iOS;
/// anything else (bare Mach-O) → `None` (caller falls back to the backend's platform).
pub fn infer_platform(path: &Path) -> Option<Platform> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("ipa") => Some(Platform::Ios),
        Some("app") if path.join("Contents").join("MacOS").is_dir() => Some(Platform::Macos),
        Some("app") => Some(Platform::Ios),
        _ => None,
    }
}

/// Best-effort `CFBundleIdentifier` from an XML `Info.plist` inside an `.app`
/// (`Info.plist` for iOS, `Contents/Info.plist` for macOS). Binary plists yield `None`.
pub fn read_bundle_id(app: &Path) -> Option<String> {
    let candidates: [PathBuf; 2] = [
        app.join("Info.plist"),
        app.join("Contents").join("Info.plist"),
    ];
    let text = candidates
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())?;
    bundle_id_from_plist_xml(&text)
}

/// Extract `<key>CFBundleIdentifier</key><string>…</string>` from XML plist text.
pub fn bundle_id_from_plist_xml(text: &str) -> Option<String> {
    let after = &text
        [text.find("<key>CFBundleIdentifier</key>")? + "<key>CFBundleIdentifier</key>".len()..];
    let start = after.find("<string>")? + "<string>".len();
    // Only whitespace may sit between the key and its <string>.
    if !after[..start - "<string>".len()].trim().is_empty() {
        return None;
    }
    let end = after[start..].find("</string>")?;
    let id = after[start..start + end].trim();
    (!id.is_empty()).then(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(
        role: &str,
        label: Option<&str>,
        frame: (f64, f64, f64, f64),
        children: Vec<UiNode>,
    ) -> UiNode {
        UiNode {
            role: role.into(),
            label: label.map(Into::into),
            frame: Rect {
                x: frame.0,
                y: frame.1,
                width: frame.2,
                height: frame.3,
            },
            enabled: true,
            visible: true,
            children,
            ..Default::default()
        }
    }

    fn sample() -> UiNode {
        let login = node("Button", Some("Log In"), (20.0, 100.0, 100.0, 40.0), vec![]);
        let wrapper = node(
            "Other",
            None,
            (0.0, 0.0, 390.0, 844.0),
            vec![node("Other", None, (0.0, 0.0, 1.0, 1.0), vec![login])],
        );
        let mut hidden = node("Button", Some("Secret"), (0.0, 0.0, 10.0, 10.0), vec![]);
        hidden.visible = false;
        let mut disabled = node("Button", Some("Next"), (0.0, 200.0, 50.0, 50.0), vec![]);
        disabled.enabled = false;
        node(
            "Application",
            Some("Demo"),
            (0.0, 0.0, 390.0, 844.0),
            vec![wrapper, hidden, disabled],
        )
    }

    #[test]
    fn error_messages_carry_hints() {
        let m = error_message("tap", &Error::tool_missing("xtool", "install xtool"));
        assert!(m.starts_with("tap failed: required tool 'xtool'"));
        assert!(m.contains("`doctor`"));
        let m = error_message("tap_element", &Error::NotFound("Login".into()));
        assert!(m.contains("`ui_tree`"));
        let r = error_result("boot", &Error::protocol("boom"));
        assert_eq!(r.is_error, Some(true));
        let m = error_message(
            "build",
            &Error::Process {
                command: "x".into(),
                code: Some(1),
                stderr: "e".into(),
            },
        );
        assert!(m.contains("fix the project"));
    }

    #[test]
    fn hints_are_operation_specific() {
        // Regression: the Unsupported hint sent agents to tap screenshot *pixels*.
        let un = Error::unsupported("vphone", "ui_tree needs WebDriverAgent");
        for op in ["ui_tree", "tap_element", "type_text", "press_button"] {
            let m = error_message(op, &un);
            assert!(m.contains("divided by the screen scale"), "{m}");
            assert!(!m.contains("coordinates from `screenshot`"), "{m}");
        }
        assert!(error_message("ui_tree", &un).contains("wda_port"));
        // Regression: build/sign timeouts must not blame the device.
        let t = Error::Timeout(std::time::Duration::from_secs(1), "build".into());
        for op in ["build", "sign"] {
            let m = error_message(op, &t);
            assert!(!m.contains("booting"), "{m}");
            assert!(m.contains("`doctor`"), "{m}");
        }
        assert!(error_message("boot", &t).contains("booting"));
    }

    #[test]
    fn coord_and_string_validation() {
        assert_eq!(check_coord("x", 3.5).unwrap(), 3.5);
        assert!(check_coord("x", -1.0).is_err());
        assert!(check_coord("x", f64::NAN).is_err());
        assert!(check_coord("x", f64::INFINITY).is_err());
        assert_eq!(non_empty("t", "  a ").unwrap(), "a");
        assert!(non_empty("t", "  ").is_err());
    }

    #[test]
    fn prune_collapses_hides_and_centers() {
        let (v, st) = prune_tree(&sample(), 10);
        assert_eq!(v["role"], "Application");
        let kids = v["children"].as_array().unwrap();
        // wrapper chain collapsed to the button; hidden button dropped.
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[0]["label"], "Log In");
        assert_eq!(kids[0]["center"], json!([70.0, 120.0]));
        assert_eq!(kids[0]["frame"], json!([20.0, 100.0, 100.0, 40.0]));
        assert_eq!(kids[1]["enabled"], false);
        assert!(kids[1].get("children").is_none());
        assert_eq!(
            st,
            PruneStats {
                shown: 3,
                truncated: 0,
                hidden: 1
            }
        );
    }

    #[test]
    fn prune_truncates_by_depth() {
        let (v, st) = prune_tree(&sample(), 0);
        assert!(v.get("children").is_none());
        assert_eq!(v["truncated"], 5);
        assert_eq!(st.truncated, 5);
        assert_eq!(st.shown, 1);
    }

    #[test]
    fn prune_keeps_visible_children_of_invisible_parents() {
        // Invisible container (not a single-child wrapper) holding one visible button.
        let mut container = node(
            "Other",
            Some("Panel"),
            (0.0, 0.0, 100.0, 100.0),
            vec![node("Button", Some("OK"), (10.0, 10.0, 20.0, 20.0), vec![])],
        );
        container.visible = false;
        let root = node(
            "Application",
            None,
            (0.0, 0.0, 390.0, 844.0),
            vec![container],
        );
        let (v, st) = prune_tree(&root, 10);
        assert_eq!(v["children"][0]["visible"], false);
        assert_eq!(v["children"][0]["children"][0]["label"], "OK");
        assert_eq!(st.hidden, 0);
        assert_eq!(find_element(&root, "OK").unwrap().role, "Button");
        assert_eq!(candidate_labels(&root, 10), vec!["OK"]);
    }

    #[test]
    fn prune_falls_back_to_unfiltered_when_nothing_visible() {
        fn hide(n: &mut UiNode) {
            n.visible = false;
            n.children.iter_mut().for_each(hide);
        }
        let mut t = sample();
        hide(&mut t);
        let (v, st) = prune_tree(&t, 10);
        assert_eq!(v["role"], "Application");
        assert_eq!(v["children"].as_array().unwrap().len(), 3);
        assert!(v.get("visible").is_none());
        assert_eq!(st.hidden, 0);
        // Default-constructed nodes (visible=false) still produce a usable tree.
        let (v, _) = prune_tree(
            &UiNode {
                role: "Window".into(),
                ..Default::default()
            },
            3,
        );
        assert_eq!(v["role"], "Window");
    }

    #[test]
    fn find_element_exact_then_fuzzy() {
        let t = sample();
        assert_eq!(find_element(&t, "Log In").unwrap().role, "Button");
        assert_eq!(
            find_element(&t, "log").unwrap().label.as_deref(),
            Some("Log In")
        );
        // Invisible nodes are skipped by the fuzzy pass but still reachable by exact find.
        assert_eq!(
            find_element(&t, "Secret").unwrap().label.as_deref(),
            Some("Secret")
        );
        assert!(find_element(&t, "nothing here").is_none());
        // The fuzzy pass skips the root, so a substring of the app name taps nothing.
        assert!(find_element(&t, "dem").is_none());
        assert_eq!(find_element(&t, "Demo").unwrap().role, "Application");
        let c = candidate_labels(&t, 10);
        assert_eq!(c, vec!["Demo", "Log In", "Next"]);
        assert_eq!(candidate_labels(&t, 1), vec!["Demo"]);
    }

    #[test]
    fn logs_format() {
        let lines = vec![
            LogLine {
                timestamp: Some("12:00".into()),
                level: Some("Error".into()),
                process: Some("Demo".into()),
                message: "boom".into(),
            },
            LogLine {
                timestamp: None,
                level: None,
                process: None,
                message: "plain".into(),
            },
        ];
        assert_eq!(format_logs(&lines), "12:00 [Error] Demo: boom\nplain\n");
        assert_eq!(format_logs(&[]), "");
    }

    #[test]
    fn platform_inference() {
        let dir = tempfile::tempdir().unwrap();
        let mac = dir.path().join("Mac.app");
        std::fs::create_dir_all(mac.join("Contents/MacOS")).unwrap();
        let ios = dir.path().join("Phone.app");
        std::fs::create_dir_all(&ios).unwrap();
        assert_eq!(infer_platform(&mac), Some(Platform::Macos));
        assert_eq!(infer_platform(&ios), Some(Platform::Ios));
        assert_eq!(infer_platform(Path::new("x.IPA")), Some(Platform::Ios));
        assert_eq!(infer_platform(Path::new("bin")), None);
    }

    #[test]
    fn bundle_id_parsing() {
        let xml = "<plist><dict><key>CFBundleName</key><string>X</string>\n<key>CFBundleIdentifier</key>\n  <string> com.example.demo </string></dict></plist>";
        assert_eq!(
            bundle_id_from_plist_xml(xml).as_deref(),
            Some("com.example.demo")
        );
        assert_eq!(
            bundle_id_from_plist_xml("<key>CFBundleIdentifier</key><true/><string>no</string>"),
            None
        );
        assert_eq!(bundle_id_from_plist_xml("nothing"), None);
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("A.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), xml).unwrap();
        assert_eq!(read_bundle_id(&app).as_deref(), Some("com.example.demo"));
    }
}
