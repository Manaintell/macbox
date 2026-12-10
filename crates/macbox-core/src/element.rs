//! Direct element actions: press a control or set a field's text by naming the element
//! (label, identifier, value or inspector path) instead of sending pointer and key events.
//!
//! Optional capability: [`crate::DeviceBackend::element_actions`] returns `Some` only for
//! backends that can reach the app's views (today the Darling backend with
//! `libmacbox_inspector.dylib`). The `macbox` CLI (`press`, `set-text`) and the MCP server
//! (`tap_element`, `type_text` with `element`, `act`) prefer it when present.

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::{Error, Rect, Result};

/// How an action names its element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetKey {
    /// Button title, static text, placeholder, then `accessibilityLabel` / tooltip.
    Label(String),
    /// `accessibilityIdentifier`, else `-[NSView identifier]`.
    Identifier(String),
    /// The node's `value`.
    Value(String),
    /// A node's `path` from the inspector tree (e.g. `0/0/3`); exact but not stable across
    /// view changes. [`ElementActions::inspector_raw_tree`] shows paths.
    Path(String),
}

/// An element for [`ElementActions`]: a key, optionally narrowed by role (`Button`, `TextField`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementTarget {
    pub key: TargetKey,
    pub role: Option<String>,
}

impl ElementTarget {
    pub fn label(s: impl Into<String>) -> Self {
        Self {
            key: TargetKey::Label(s.into()),
            role: None,
        }
    }

    pub fn path(s: impl Into<String>) -> Self {
        Self {
            key: TargetKey::Path(s.into()),
            role: None,
        }
    }

    pub fn identifier(s: impl Into<String>) -> Self {
        Self {
            key: TargetKey::Identifier(s.into()),
            role: None,
        }
    }

    pub fn with_role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    /// `path:0/0/3`, `id:name`, `value:x`, `label:x`, else the whole string is a label.
    pub fn parse(s: &str) -> Self {
        let key = if let Some(p) = s.strip_prefix("path:") {
            TargetKey::Path(p.into())
        } else if let Some(p) = s.strip_prefix("id:") {
            TargetKey::Identifier(p.into())
        } else if let Some(p) = s.strip_prefix("value:") {
            TargetKey::Value(p.into())
        } else {
            TargetKey::Label(s.strip_prefix("label:").unwrap_or(s).into())
        };
        Self { key, role: None }
    }

    fn key_field(&self) -> (&'static str, &str) {
        match &self.key {
            TargetKey::Label(s) => ("label", s),
            TargetKey::Identifier(s) => ("identifier", s),
            TargetKey::Value(s) => ("value", s),
            TargetKey::Path(s) => ("path", s),
        }
    }

    /// A request `{"id":id,"cmd":cmd,<key>:…,["role":…]}`.
    pub fn request(&self, id: u64, cmd: &str) -> Value {
        let (k, v) = self.key_field();
        let mut r = json!({"id": id, "cmd": cmd});
        r[k] = json!(v);
        if let Some(role) = &self.role {
            r["role"] = json!(role);
        }
        r
    }

    /// Depth-first search of an inspector tree (raw JSON, which keeps `path`) for this target,
    /// with the inspector's rules: the first match wins.
    pub fn find_in<'a>(&self, node: &'a Value) -> Option<&'a Value> {
        let (k, want) = self.key_field();
        let role_ok = self
            .role
            .as_deref()
            .is_none_or(|r| node["role"].as_str() == Some(r));
        if role_ok && node[k].as_str() == Some(want) {
            return Some(node);
        }
        node["children"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|c| self.find_in(c))
    }
}

impl std::fmt::Display for ElementTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (k, v) = self.key_field();
        write!(f, "{k} {v:?}")?;
        if let Some(r) = &self.role {
            write!(f, " (role {r})")?;
        }
        Ok(())
    }
}

/// How an action reached its element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionPath {
    /// The inspector's direct action (`performClick:`, `setStringValue:`).
    Inspector,
    /// The element is not an NSControl: a pixel tap at its centre (plus typing for `set_text`).
    Pixel,
}

/// Result of an [`ElementActions`] call.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementHit {
    /// The app that has the element.
    pub bundle_id: String,
    pub role: String,
    /// X11 root pixels.
    pub frame: Rect,
    pub via: ActionPath,
}

/// Direct element actions, for backends that can reach the app's views (the Darling backend
/// with the macbox inspector). Optional: a backend offers them through
/// [`crate::DeviceBackend::element_actions`]; callers fall back to pixel input when it returns
/// `None`.
#[async_trait]
pub trait ElementActions: Send + Sync {
    /// Is the inspector configured (a dylib path is set)? Apps launched before it was set have
    /// no socket.
    fn inspector_enabled(&self) -> bool;

    /// Press a button-like control through its target/action (no pointer events). A non-control
    /// view falls back to a pixel tap at its centre.
    async fn press_element(&self, target: &ElementTarget) -> Result<ElementHit>;

    /// Replace a text field's string (`-setStringValue:`, without sending its action). This
    /// sidesteps keyboard focus entirely, including Darling's AppKit bug where a field stops
    /// taking keys after its action cleared it (docs/DARLING.md). A non-control view falls back
    /// to a tap at its centre and typing.
    async fn set_text(&self, target: &ElementTarget, text: &str) -> Result<ElementHit>;

    /// The inspector's own tree per app (newest first) as `(bundle id, tree)`. Unlike
    /// [`crate::DeviceBackend::ui_tree`] it keeps extra fields such as `path` (usable as
    /// `path:<p>` in [`ElementTarget::parse`]). Default: unsupported.
    async fn inspector_raw_tree(&self) -> Result<Vec<(String, Value)>> {
        Err(Error::unsupported(
            "element-actions",
            "inspector_raw_tree (this backend has no raw inspector tree)",
        ))
    }
}
