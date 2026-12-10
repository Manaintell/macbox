//! Parsing of WDA's `GET /source?format=json` tree into [`UiNode`].
//!
//! Node shape (XCUIApplication+FBHelpers.m:190-312): `type` (already unprefixed),
//! `rawIdentifier`, `name`, `value`, `label` (string or null), `rect` {x,y,width,height},
//! string flags `isEnabled` / `isVisible` ("0"/"1"), and an optional `children` array.

use macbox_core::{Error, Rect, Result, UiNode};
use serde_json::{Map, Value};

const TYPE_PREFIX: &str = "XCUIElementType";

/// Convert one WDA JSON source node (and its subtree) into a [`UiNode`].
///
/// - `role` comes from `type`, with any `XCUIElementType` prefix stripped.
/// - `identifier` is `rawIdentifier`, falling back to `name` when `name` differs from `label`
///   (WDA's `name` is the identifier if non-empty, else the label:
///   XCUIElement+FBWebDriverAttributes.m:118-126).
/// - `frame` comes from the `rect` object (the `frame` key is a CGRect *string* and is ignored).
/// - `enabled` / `visible` accept "0"/"1" strings, booleans or numbers; absent means `true`.
///
/// Returns [`Error::Protocol`] if `json` (or any child) is not an object.
pub fn parse_source(json: &Value) -> Result<UiNode> {
    let obj = json.as_object().ok_or_else(|| {
        Error::protocol(format!(
            "WDA source node is not a JSON object: {}",
            truncate(json)
        ))
    })?;

    let role = str_field(obj, "type")
        .map(|t| t.strip_prefix(TYPE_PREFIX).unwrap_or(t).to_string())
        .unwrap_or_else(|| "Other".to_string());
    let label = str_field(obj, "label").map(str::to_string);
    let name = str_field(obj, "name").map(str::to_string);
    let identifier = str_field(obj, "rawIdentifier")
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| name.filter(|n| !n.is_empty() && Some(n) != label.as_ref()));
    let value = match obj.get("value") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    };

    let frame = obj.get("rect").map(parse_rect).unwrap_or_default();

    let children = match obj.get("children") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.iter().map(parse_source).collect::<Result<Vec<_>>>()?,
        Some(other) => {
            return Err(Error::protocol(format!(
                "WDA source 'children' is not an array: {}",
                truncate(other)
            )));
        }
    };

    Ok(UiNode {
        role,
        label,
        identifier,
        value,
        frame,
        enabled: flag(obj.get("isEnabled")),
        visible: flag(obj.get("isVisible")),
        children,
    })
}

fn str_field<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str)
}

fn parse_rect(v: &Value) -> Rect {
    let num = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    Rect {
        x: num("x"),
        y: num("y"),
        width: num("width"),
        height: num("height"),
    }
}

/// WDA serialises booleans as the strings "0"/"1". Missing/unknown means true.
fn flag(v: Option<&Value>) -> bool {
    match v {
        Some(Value::String(s)) => !matches!(s.trim(), "0" | "false" | "NO" | "no"),
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        _ => true,
    }
}

fn truncate(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 200 {
        let mut end = 200;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &s[..end])
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "type": "Application",
            "rawIdentifier": null,
            "name": "Demo",
            "label": "Demo",
            "value": null,
            "rect": {"x": 0, "y": 0, "width": 390, "height": 844},
            "frame": "{{0, 0}, {390, 844}}",
            "isEnabled": "1",
            "isVisible": "1",
            "children": [
                {
                    "type": "XCUIElementTypeButton",
                    "rawIdentifier": "login-btn",
                    "name": "login-btn",
                    "label": "Log in",
                    "value": null,
                    "rect": {"x": 20.5, "y": 700, "width": 350, "height": 44},
                    "isEnabled": "0",
                    "isVisible": "1"
                },
                {
                    "type": "TextField",
                    "rawIdentifier": null,
                    "name": "email",
                    "label": "Email",
                    "value": "a@b.c",
                    "rect": {"x": 20, "y": 300, "width": 350, "height": 30},
                    "isEnabled": "1",
                    "isVisible": "0",
                    "placeholderValue": "you@example.com"
                }
            ]
        })
    }

    #[test]
    fn parses_tree() {
        let root = parse_source(&sample()).unwrap();
        assert_eq!(root.role, "Application");
        assert_eq!(root.label.as_deref(), Some("Demo"));
        // name == label and no rawIdentifier -> no identifier
        assert_eq!(root.identifier, None);
        assert_eq!(
            root.frame,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 390.0,
                height: 844.0
            }
        );
        assert!(root.enabled && root.visible);
        assert_eq!(root.count(), 3);

        let btn = &root.children[0];
        assert_eq!(btn.role, "Button", "XCUIElementType prefix stripped");
        assert_eq!(btn.identifier.as_deref(), Some("login-btn"));
        assert_eq!(btn.label.as_deref(), Some("Log in"));
        assert!(!btn.enabled);
        assert_eq!(btn.frame.x, 20.5);
        assert!(btn.children.is_empty());

        let tf = &root.children[1];
        assert_eq!(tf.role, "TextField");
        assert_eq!(
            tf.identifier.as_deref(),
            Some("email"),
            "falls back to name when it differs from label"
        );
        assert_eq!(tf.value.as_deref(), Some("a@b.c"));
        assert!(!tf.visible);
        assert_eq!(root.find("Log in").unwrap().role, "Button");
    }

    #[test]
    fn defaults_for_missing_fields() {
        let n = parse_source(&json!({})).unwrap();
        assert_eq!(n.role, "Other");
        assert!(n.enabled && n.visible);
        assert_eq!(n.frame, Rect::default());
        let n = parse_source(
            &json!({"type": "Cell", "isEnabled": false, "isVisible": true, "value": 3}),
        )
        .unwrap();
        assert!(!n.enabled && n.visible);
        assert_eq!(n.value.as_deref(), Some("3"));
    }

    #[test]
    fn rejects_non_objects() {
        assert!(matches!(parse_source(&json!("x")), Err(Error::Protocol(_))));
        assert!(matches!(
            parse_source(&json!({"children": [1]})),
            Err(Error::Protocol(_))
        ));
        assert!(matches!(
            parse_source(&json!({"children": {}})),
            Err(Error::Protocol(_))
        ));
    }
}
