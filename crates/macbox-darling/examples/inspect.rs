//! Drive a detached `macbox --backend darling` session through the inspector: the UI tree and
//! the direct actions of [`ElementActions`] (the same actions as `macbox press` / `macbox set-text`
//! and `macbox ui-tree --raw`).
//!
//! ```text
//! cargo run -p macbox-darling --example inspect -- tree
//! cargo run -p macbox-darling --example inspect -- raw-tree
//! cargo run -p macbox-darling --example inspect -- press 'Add note' [--role Button]
//! cargo run -p macbox-darling --example inspect -- set-text path:0/0/0 'Buy milk' [--role TextField]
//! ```
//!
//! Uses the same session as the CLI (`$MACBOX_DARLING_STATE`, `$MACBOX_DARLING_DISPLAY`) and the
//! same discovery (`$MACBOX_INSPECTOR_DYLIB`, ...). Targets: `path:…`, `id:…`, `value:…`,
//! `label:…` or a bare label. Prints one JSON line; exits 1 on error.

use macbox_core::DeviceBackend;
use macbox_darling::{DarlingBackend, DarlingConfig, ElementActions, ElementHit, ElementTarget};
use serde_json::json;

fn hit_json(h: &ElementHit) -> serde_json::Value {
    json!({"ok": true, "bundle_id": h.bundle_id, "role": h.role, "frame": h.frame,
           "via": format!("{:?}", h.via).to_lowercase()})
}

async fn run(args: &[String]) -> Result<serde_json::Value, String> {
    let cfg = DarlingConfig {
        state_dir: Some(macbox_darling::default_state_dir()),
        display: std::env::var("MACBOX_DARLING_DISPLAY")
            .ok()
            .filter(|d| !d.trim().is_empty()),
        ..DarlingConfig::default()
    };
    let b = DarlingBackend::new(cfg);
    let mut pos: Vec<&str> = Vec::new();
    let mut role = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--role" {
            role = it.next().cloned();
        } else {
            pos.push(a);
        }
    }
    let target = |s: &str| {
        let t = ElementTarget::parse(s);
        match &role {
            Some(r) => t.with_role(r.clone()),
            None => t,
        }
    };
    let e = |e: macbox_core::Error| e.to_string();
    match pos.as_slice() {
        ["tree"] => {
            Ok(serde_json::to_value(b.ui_tree().await.map_err(e)?).map_err(|x| x.to_string())?)
        }
        ["raw-tree"] => Ok(json!(b
            .inspector_raw_tree()
            .await
            .map_err(e)?
            .into_iter()
            .map(|(id, t)| json!({"bundle_id": id, "tree": t}))
            .collect::<Vec<_>>())),
        ["press", t] => Ok(hit_json(&b.press_element(&target(t)).await.map_err(e)?)),
        ["set-text", t, text] => Ok(hit_json(&b.set_text(&target(t), text).await.map_err(e)?)),
        _ => Err(
            "usage: inspect tree | raw-tree | press <target> | set-text <target> <text> [--role R]"
                .into(),
        ),
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args).await {
        Ok(v) => println!("{v}"),
        Err(e) => {
            println!("{}", json!({"ok": false, "error": e}));
            std::process::exit(1);
        }
    }
}
