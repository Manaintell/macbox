//! Mapping `Accessibility.getFullAXTree` into [`UiNode`].
//!
//! `getFullAXTree` returns a flat `nodes` array of `AXNode {nodeId, ignored, role?, name?,
//! value?, properties?, parentId?, childIds?, backendDOMNodeId?}` where role/name/value are
//! `AXValue {type, value?}` (devtools-protocol 1.3, Accessibility domain).
//!
//! - Ignored nodes are dropped and their children hoisted into the nearest kept ancestor.
//! - `properties` `disabled: true` => `enabled = false`; `hidden: true` => `visible = false`.
//! - Frames are filled in afterwards from `DOM.getBoxModel` (see [`apply_box_model`]).
//! - Output is bounded by a node count and a depth; cycles are ignored.

use std::collections::{HashMap, HashSet};

use macbox_core::{Rect, UiNode};
use serde_json::Value;

/// Hard recursion limit for the AX tree.
pub const MAX_DEPTH: usize = 256;

/// Stringify an `AXValue.value`: strings as-is, numbers/bools via JSON, null/empty => None.
pub fn ax_value_string(v: Option<&Value>) -> Option<String> {
    let inner = v?.get("value")?;
    let s = match inner {
        Value::Null => return None,
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn prop_true(node: &Value, name: &str) -> bool {
    node.get("properties")
        .and_then(Value::as_array)
        .is_some_and(|props| {
            props.iter().any(|p| {
                p.get("name").and_then(Value::as_str) == Some(name)
                    && p.get("value")
                        .and_then(|v| v.get("value"))
                        .and_then(Value::as_bool)
                        == Some(true)
            })
        })
}

/// A node that needs a frame: its index path from the root and its `backendDOMNodeId`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameRequest {
    pub path: Vec<usize>,
    pub backend_node_id: i64,
}

/// Result of [`build_ui_tree`].
#[derive(Debug, Clone, PartialEq)]
pub struct AxTree {
    pub root: UiNode,
    /// Nodes with a DOM node, in depth-first order, at most `max_frames`.
    pub frame_requests: Vec<FrameRequest>,
    /// True if nodes were dropped by the node or depth limit.
    pub truncated: bool,
}

struct Builder<'a> {
    by_id: HashMap<&'a str, &'a Value>,
    visited: HashSet<&'a str>,
    count: usize,
    max_nodes: usize,
    max_frames: usize,
    frames: Vec<FrameRequest>,
    truncated: bool,
}

fn node_id(n: &Value) -> Option<&str> {
    n.get("nodeId").and_then(Value::as_str)
}

impl<'a> Builder<'a> {
    /// Build the kept nodes for `id`: one node, or the hoisted children of an ignored node.
    fn build(&mut self, id: &'a str, depth: usize, path: &mut Vec<usize>, out: &mut Vec<UiNode>) {
        if depth > MAX_DEPTH || self.count >= self.max_nodes {
            self.truncated = true;
            return;
        }
        if !self.visited.insert(id) {
            return;
        }
        let Some(&node) = self.by_id.get(id) else {
            return;
        };
        let child_ids: Vec<&'a str> = node
            .get("childIds")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let ignored = node
            .get("ignored")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if ignored {
            for c in child_ids {
                self.build(c, depth + 1, path, out);
            }
            return;
        }
        self.count += 1;
        let mut ui = UiNode {
            role: ax_value_string(node.get("role")).unwrap_or_else(|| "unknown".into()),
            label: ax_value_string(node.get("name")),
            value: ax_value_string(node.get("value")),
            enabled: !prop_true(node, "disabled"),
            visible: !prop_true(node, "hidden"),
            ..Default::default()
        };
        path.push(out.len());
        if let Some(b) = node.get("backendDOMNodeId").and_then(Value::as_i64) {
            if self.frames.len() < self.max_frames {
                self.frames.push(FrameRequest {
                    path: path.clone(),
                    backend_node_id: b,
                });
            }
        }
        let mut children = Vec::new();
        for c in child_ids {
            self.build(c, depth + 1, path, &mut children);
        }
        path.pop();
        ui.children = children;
        out.push(ui);
    }
}

/// Build a [`UiNode`] tree from `getFullAXTree`'s `nodes`, keeping at most `max_nodes` nodes
/// and asking for at most `max_frames` frames. Several roots (or an ignored root) are wrapped
/// in a synthetic `"RootWebArea"` node.
pub fn build_ui_tree(nodes: &[Value], max_nodes: usize, max_frames: usize) -> AxTree {
    let by_id: HashMap<&str, &Value> = nodes
        .iter()
        .filter_map(|n| Some((node_id(n)?, n)))
        .collect();
    let roots: Vec<&str> = nodes
        .iter()
        .filter(|n| {
            n.get("parentId")
                .and_then(Value::as_str)
                .is_none_or(|p| !by_id.contains_key(p))
        })
        .filter_map(node_id)
        .collect();
    let mut b = Builder {
        by_id,
        visited: HashSet::new(),
        count: 0,
        max_nodes: max_nodes.max(1),
        max_frames,
        frames: Vec::new(),
        truncated: false,
    };
    let mut top = Vec::new();
    let mut path = Vec::new();
    for r in roots {
        b.build(r, 0, &mut path, &mut top);
    }
    let (root, frames) = if top.len() == 1 {
        let root = top.pop().unwrap_or_default();
        // Paths start with the index in `top` (always 0 here); strip it.
        let frames = b
            .frames
            .into_iter()
            .map(|mut f| {
                f.path.remove(0);
                f
            })
            .collect();
        (root, frames)
    } else {
        let root = UiNode {
            role: "RootWebArea".into(),
            children: top,
            ..Default::default()
        };
        (root, b.frames)
    };
    AxTree {
        root,
        frame_requests: frames,
        truncated: b.truncated,
    }
}

/// Bounding rectangle of a `DOM.getBoxModel` result's `model.border` quad
/// (8 numbers: x1,y1 .. x4,y4, CSS pixels).
pub fn rect_from_box_model(result: &Value) -> Option<Rect> {
    let quad = result.get("model")?.get("border")?.as_array()?;
    if quad.len() != 8 {
        return None;
    }
    let nums: Vec<f64> = quad.iter().map(Value::as_f64).collect::<Option<_>>()?;
    if nums.iter().any(|n| !n.is_finite()) {
        return None;
    }
    let xs = [nums[0], nums[2], nums[4], nums[6]];
    let ys = [nums[1], nums[3], nums[5], nums[7]];
    let min = |a: &[f64]| a.iter().copied().fold(f64::INFINITY, f64::min);
    let max = |a: &[f64]| a.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Some(Rect {
        x: min(&xs),
        y: min(&ys),
        width: max(&xs) - min(&xs),
        height: max(&ys) - min(&ys),
    })
}

/// Set the frame of the node at `path` (child indices from `root`).
pub fn apply_box_model(root: &mut UiNode, path: &[usize], rect: Rect) {
    let mut n = root;
    for &i in path {
        match n.children.get_mut(i) {
            Some(c) => n = c,
            None => return,
        }
    }
    n.frame = rect;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Vec<Value> {
        serde_json::from_value(json!([
            {"nodeId":"1","ignored":false,"role":{"type":"internalRole","value":"RootWebArea"},
             "name":{"type":"computedString","value":"My App"},"childIds":["2"],"backendDOMNodeId":10},
            {"nodeId":"2","ignored":true,"role":{"type":"role","value":"none"},"parentId":"1","childIds":["3","4"]},
            {"nodeId":"3","ignored":false,"role":{"type":"role","value":"button"},
             "name":{"type":"computedString","value":"Login"},"parentId":"2","childIds":[],"backendDOMNodeId":11,
             "properties":[{"name":"disabled","value":{"type":"boolean","value":true}}]},
            {"nodeId":"4","ignored":false,"role":{"type":"role","value":"slider"},
             "value":{"type":"number","value":42},"parentId":"2","childIds":["1"],"backendDOMNodeId":12,
             "properties":[{"name":"hidden","value":{"type":"boolean","value":true}}]}
        ]))
        .unwrap()
    }

    #[test]
    fn maps_and_hoists() {
        let t = build_ui_tree(&sample(), 100, 100);
        assert_eq!(t.root.role, "RootWebArea");
        assert_eq!(t.root.label.as_deref(), Some("My App"));
        assert_eq!(t.root.children.len(), 2, "ignored node's children hoisted");
        let b = &t.root.children[0];
        assert_eq!(
            (b.role.as_str(), b.label.as_deref(), b.enabled),
            ("button", Some("Login"), false)
        );
        let s = &t.root.children[1];
        assert_eq!((s.value.as_deref(), s.visible), (Some("42"), false));
        assert!(s.children.is_empty(), "cycle back to root ignored");
        assert_eq!(
            t.frame_requests,
            vec![
                FrameRequest {
                    path: vec![],
                    backend_node_id: 10
                },
                FrameRequest {
                    path: vec![0],
                    backend_node_id: 11
                },
                FrameRequest {
                    path: vec![1],
                    backend_node_id: 12
                },
            ]
        );
        assert!(!t.truncated);
    }

    #[test]
    fn bounds_nodes_and_frames() {
        let t = build_ui_tree(&sample(), 2, 1);
        assert_eq!(t.root.count(), 2);
        assert!(t.truncated);
        assert_eq!(t.frame_requests.len(), 1);
    }

    #[test]
    fn empty_and_multi_root() {
        let t = build_ui_tree(&[], 10, 10);
        assert_eq!(t.root.role, "RootWebArea");
        assert!(t.root.children.is_empty());
        let nodes: Vec<Value> = vec![
            json!({"nodeId":"a","ignored":false,"role":{"type":"role","value":"x"},"backendDOMNodeId":1}),
            json!({"nodeId":"b","ignored":false,"role":{"type":"role","value":"y"}}),
        ];
        let t = build_ui_tree(&nodes, 10, 10);
        assert_eq!(t.root.children.len(), 2);
        assert_eq!(t.frame_requests[0].path, vec![0]);
    }

    #[test]
    fn box_model_rect_and_apply() {
        let r = rect_from_box_model(
            &json!({"model":{"border":[10,20,110,20,110,70,10,70],"width":100,"height":50}}),
        )
        .unwrap();
        assert_eq!(
            r,
            Rect {
                x: 10.0,
                y: 20.0,
                width: 100.0,
                height: 50.0
            }
        );
        assert!(rect_from_box_model(&json!({"model":{"border":[1,2]}})).is_none());
        assert!(rect_from_box_model(&json!({})).is_none());
        let mut t = build_ui_tree(&sample(), 100, 100).root;
        apply_box_model(&mut t, &[1], r);
        assert_eq!(t.children[1].frame, r);
        apply_box_model(&mut t, &[9, 9], r); // out of range: no panic
    }

    #[test]
    fn value_strings() {
        assert_eq!(
            ax_value_string(Some(&json!({"type":"boolean","value":false}))).as_deref(),
            Some("false")
        );
        assert_eq!(
            ax_value_string(Some(&json!({"type":"string","value":"  "}))),
            None
        );
        assert_eq!(
            ax_value_string(Some(&json!({"type":"valueUndefined"}))),
            None
        );
        assert_eq!(ax_value_string(None), None);
    }
}
