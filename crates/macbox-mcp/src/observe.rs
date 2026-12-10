//! Pure helpers behind `observe`, `act` and the screenshot options: a compact text rendering
//! of the pruned UI tree, interactive-role detection, change-detection state tokens and
//! screenshot downscale / re-encode. Everything here is synchronous and unit tested.

use std::fmt::Write as _;
use std::io::Cursor;

use image::imageops::FilterType;
use image::ImageEncoder as _;
use macbox_core::{ImageFormat, Screenshot};
use serde_json::Value;

/// Roles (compared case-insensitively, after stripping `XCUIElementType` / `AX` prefixes)
/// that `only_interactive` keeps. Covers WDA (iOS), AX (macOS) and Chrome DevTools
/// (electron) role names.
const INTERACTIVE_ROLES: &[&str] = &[
    "button",
    "cell",
    "checkbox",
    "colorwell",
    "combobox",
    "datepicker",
    "gridcell",
    "incrementor",
    "key",
    "link",
    "listitem",
    "menubutton",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "picker",
    "pickerwheel",
    "popupbutton",
    "radio",
    "radiobutton",
    "row",
    "searchbox",
    "searchfield",
    "securetextfield",
    "segmentedcontrol",
    "slider",
    "spinbutton",
    "stepper",
    "switch",
    "tab",
    "textarea",
    "textbox",
    "textfield",
    "textview",
    "toggle",
];

/// True if `role` is something an agent can tap or type into.
pub fn is_interactive(role: &str) -> bool {
    let r = role
        .strip_prefix("XCUIElementType")
        .or_else(|| role.strip_prefix("AX"))
        .unwrap_or(role)
        .to_ascii_lowercase();
    INTERACTIVE_ROLES.contains(&r.as_str())
}

/// `70` for 70.0, `70.5` otherwise (inputs are already rounded to one decimal).
fn num(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if r.fract() == 0.0 {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

/// A string as a bare word when it has no whitespace / quotes, otherwise JSON-quoted.
fn word(s: &str) -> String {
    if !s.is_empty()
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c == '\\')
    {
        s.to_string()
    } else {
        Value::String(s.to_string()).to_string()
    }
}

/// Legend printed before a compact tree.
pub const LINE_FORMAT: &str =
    "Role \"label\" id=identifier val=value @center_x,center_y widthxheight [off=disabled] [hidden] [+N=nodes below max_depth]";

/// Counters reported with a compact rendering.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RenderStats {
    /// Lines emitted.
    pub shown: usize,
    /// Nodes skipped because `only_interactive` was set and their role is not interactive.
    pub not_interactive: usize,
    /// Nodes that would have been shown but exceeded `max_nodes`.
    pub over_limit: usize,
}

/// Render the JSON produced by [`crate::format::prune_tree`] as one line per node:
/// `Role "label" id=… val=… @cx,cy wxh` (device points), indented two spaces per level,
/// or as a flat list when `only_interactive`. Carries the same facts as the JSON
/// (frame = center ± size/2) at a fraction of the tokens.
pub fn render_compact(
    v: &Value,
    only_interactive: bool,
    max_nodes: usize,
) -> (String, RenderStats) {
    let mut out = String::new();
    let mut st = RenderStats::default();
    if !v.is_null() {
        walk(v, 0, only_interactive, max_nodes, &mut out, &mut st);
    }
    (out, st)
}

fn walk(
    v: &Value,
    depth: usize,
    only_interactive: bool,
    max_nodes: usize,
    out: &mut String,
    st: &mut RenderStats,
) {
    let role = v["role"].as_str().unwrap_or("?");
    if only_interactive && !is_interactive(role) {
        st.not_interactive += 1;
    } else if st.shown >= max_nodes {
        st.over_limit += 1;
    } else {
        st.shown += 1;
        if !only_interactive {
            out.push_str(&"  ".repeat(depth));
        }
        line(v, role, out);
    }
    if let Some(kids) = v["children"].as_array() {
        for k in kids {
            walk(k, depth + 1, only_interactive, max_nodes, out, st);
        }
    }
}

fn line(v: &Value, role: &str, out: &mut String) {
    out.push_str(role);
    if let Some(l) = v["label"].as_str() {
        let _ = write!(out, " {}", Value::String(l.to_string()));
    }
    if let Some(i) = v["identifier"].as_str() {
        let _ = write!(out, " id={}", word(i));
    }
    if let Some(x) = v["value"].as_str() {
        let _ = write!(out, " val={}", word(x));
    }
    if let Some(f) = v["frame"].as_array().filter(|f| f.len() == 4) {
        let g = |i: usize| f[i].as_f64().unwrap_or(0.0);
        let (x, y, w, h) = (g(0), g(1), g(2), g(3));
        let _ = write!(
            out,
            " @{},{} {}x{}",
            num(x + w / 2.0),
            num(y + h / 2.0),
            num(w),
            num(h)
        );
    }
    if v["enabled"] == Value::Bool(false) {
        out.push_str(" off");
    }
    if v["visible"] == Value::Bool(false) {
        out.push_str(" hidden");
    }
    if let Some(n) = v["truncated"].as_u64() {
        let _ = write!(out, " +{n}");
    }
    out.push('\n');
}

// ---------------------------------------------------------------- change detection

/// 64-bit FNV-1a: deterministic across processes (unlike `DefaultHasher`), no extra deps.
pub fn fnv64(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in *p {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        // Separator so ("ab","c") and ("a","bc") differ.
        h ^= 0xff;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// What an `observe` returned: a hash per part (tree / screenshot), each covering the raw
/// device data *and* the options it was rendered with, so a different rendering of the same
/// screen is never reported as "unchanged".
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StateToken {
    pub tree: Option<u64>,
    pub shot: Option<u64>,
}

impl StateToken {
    /// `t<hex>.s<hex>` (absent parts omitted), e.g. `t1f2e….s9a0b…`.
    pub fn encode(&self) -> String {
        let mut parts = Vec::new();
        if let Some(t) = self.tree {
            parts.push(format!("t{t:016x}"));
        }
        if let Some(s) = self.shot {
            parts.push(format!("s{s:016x}"));
        }
        if parts.is_empty() {
            "none".into()
        } else {
            parts.join(".")
        }
    }

    /// Inverse of [`encode`](Self::encode). Unknown pieces are ignored (a bad token simply
    /// means "everything changed").
    pub fn parse(s: &str) -> StateToken {
        let mut t = StateToken::default();
        for p in s.trim().split('.') {
            let hex = |r: &str| u64::from_str_radix(r, 16).ok();
            if let Some(r) = p.strip_prefix('t') {
                t.tree = hex(r);
            } else if let Some(r) = p.strip_prefix('s') {
                t.shot = hex(r);
            }
        }
        t
    }
}

// ---------------------------------------------------------------- screenshot processing

/// How to transform a screenshot before it is sent to the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImagePlan {
    /// Downscale to at most this width in pixels (never upscale). `None` = keep size.
    pub max_width: Option<u32>,
    /// Re-encode: `Some(Jpeg)` with `quality`, `Some(Png)`, or `None` = keep the original
    /// encoding (only possible when no resize happens).
    pub format: Option<ImageFormat>,
    /// JPEG quality 1-100.
    pub quality: u8,
    /// Encode as both PNG and JPEG and keep the smaller (overrides `format`). Flat UI
    /// screens are often smaller (and lossless) as PNG once downscaled; photos as JPEG.
    pub auto: bool,
}

/// A screenshot ready to send.
#[derive(Debug, Clone)]
pub struct Processed {
    pub data: Vec<u8>,
    pub format: ImageFormat,
    /// Output pixel size (0 if unknown).
    pub width: u32,
    pub height: u32,
    /// Original pixel size (0 if unknown).
    pub orig_width: u32,
    pub orig_height: u32,
    /// Set when the requested transform could not be applied and the original is returned.
    pub note: Option<String>,
}

impl Processed {
    fn original(shot: &Screenshot, note: Option<String>) -> Self {
        Processed {
            data: shot.data.clone(),
            format: shot.format,
            width: shot.width,
            height: shot.height,
            orig_width: shot.width,
            orig_height: shot.height,
            note,
        }
    }
}

/// Target size for downscaling `w`x`h` to at most `max_w` wide (aspect kept, never upscaled,
/// never 0).
pub fn scaled_size(w: u32, h: u32, max_w: u32) -> (u32, u32) {
    if max_w == 0 || w <= max_w || w == 0 {
        return (w, h);
    }
    let nh = ((f64::from(h) * f64::from(max_w) / f64::from(w)).round() as u32).max(1);
    (max_w, nh)
}

/// Apply `plan` to `shot`. CPU-bound: call from `spawn_blocking`. Never fails: when the
/// image cannot be decoded or encoded the original bytes come back with a `note`.
pub fn process_image(shot: &Screenshot, plan: ImagePlan) -> Processed {
    let wants_resize = plan
        .max_width
        .is_some_and(|m| m > 0 && (shot.width == 0 || shot.width > m));
    let wants_reencode = plan.auto || plan.format.is_some_and(|f| f != shot.format);
    if !wants_resize && !wants_reencode {
        return Processed::original(shot, None);
    }
    let img = match image::load_from_memory(&shot.data) {
        Ok(i) => i,
        Err(e) => {
            return Processed::original(
                shot,
                Some(format!(
                    "could not decode the screenshot to resize it ({e}); sent the original"
                )),
            )
        }
    };
    let (ow, oh) = (img.width(), img.height());
    let (nw, nh) = scaled_size(ow, oh, plan.max_width.unwrap_or(0));
    let img = if (nw, nh) != (ow, oh) {
        img.resize_exact(nw, nh, FilterType::Triangle)
    } else {
        img
    };
    let encode = |format: ImageFormat| -> Result<Vec<u8>, image::ImageError> {
        let mut buf = Vec::new();
        match format {
            ImageFormat::Jpeg => {
                // JPEG has no alpha channel.
                let rgb = img.to_rgb8();
                image::codecs::jpeg::JpegEncoder::new_with_quality(
                    &mut buf,
                    plan.quality.clamp(1, 100),
                )
                .write_image(
                    rgb.as_raw(),
                    nw,
                    nh,
                    image::ExtendedColorType::Rgb8,
                )?
            }
            ImageFormat::Png => {
                img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)?
            }
        }
        Ok(buf)
    };
    let res = if plan.auto {
        match (encode(ImageFormat::Png), encode(ImageFormat::Jpeg)) {
            (Ok(p), Ok(j)) if p.len() <= j.len() => Ok((p, ImageFormat::Png)),
            (_, Ok(j)) => Ok((j, ImageFormat::Jpeg)),
            (Ok(p), Err(_)) => Ok((p, ImageFormat::Png)),
            (Err(e), Err(_)) => Err(e),
        }
    } else {
        let f = plan.format.unwrap_or(shot.format);
        encode(f).map(|b| (b, f))
    };
    match res {
        Ok((buf, format)) => Processed {
            data: buf,
            format,
            width: nw,
            height: nh,
            orig_width: ow,
            orig_height: oh,
            note: None,
        },
        Err(e) => Processed::original(
            shot,
            Some(format!(
                "could not re-encode the screenshot ({e}); sent the original"
            )),
        ),
    }
}

/// One sentence telling the model how image pixels map to device points.
///
/// `point_size` is the screen size in device points (the UI tree root frame), if known.
pub fn scale_note(p: &Processed, point_size: Option<(f64, f64)>) -> String {
    if p.width == 0 {
        return "Image size unknown; tap/swipe take device points (screenshot pixels ÷ screen scale, usually 3 on iPhone).".into();
    }
    let px_per_img = if p.orig_width > 0 {
        f64::from(p.orig_width) / f64::from(p.width)
    } else {
        1.0
    };
    match point_size.filter(|(w, _)| *w > 0.0) {
        Some((pw, ph)) => {
            let k = pw / f64::from(p.width);
            let screen_scale = f64::from(p.orig_width.max(p.width)) / pw;
            if (k - 1.0).abs() < 0.005 {
                format!(
                    "1 image px = 1 device point (screen {}x{} pt, scale {screen_scale:.2}x): image coordinates can be passed to `tap` as-is.",
                    num(pw),
                    num(ph)
                )
            } else {
                format!(
                    "1 image px = {k:.4} device points (screen {}x{} pt, scale {screen_scale:.2}x): tap x = image x × {k:.4}.",
                    num(pw),
                    num(ph)
                )
            }
        }
        None if (px_per_img - 1.0).abs() < 0.005 => {
            "Device-point scale unknown (no UI tree): tap/swipe take device points = image px ÷ screen scale (usually 3 on iPhone); `observe` with the tree states it exactly.".into()
        }
        None => format!(
            "1 image px = {px_per_img:.4} screenshot px; device-point scale unknown (no UI tree): device points = screenshot px ÷ screen scale (usually 3 on iPhone); `observe` with the tree states it exactly."
        ),
    }
}

/// True if a `w`x`h` image has (within 2%) the aspect ratio of a `pw`x`ph` point screen,
/// i.e. a remembered point size still matches the current orientation.
pub fn same_aspect(w: u32, h: u32, pw: f64, ph: f64) -> bool {
    if w == 0 || h == 0 || pw <= 0.0 || ph <= 0.0 {
        return false;
    }
    let a = f64::from(w) / f64::from(h);
    let b = pw / ph;
    ((a - b) / b).abs() < 0.02
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn interactive_roles_across_backends() {
        for r in [
            "Button",
            "XCUIElementTypeButton",
            "AXButton",
            "button",
            "textbox",
            "TextField",
            "Cell",
            "Switch",
            "link",
        ] {
            assert!(is_interactive(r), "{r}");
        }
        for r in [
            "StaticText",
            "Other",
            "Image",
            "Window",
            "Application",
            "RootWebArea",
            "generic",
        ] {
            assert!(!is_interactive(r), "{r}");
        }
    }

    fn sample() -> Value {
        json!({
            "role": "Application", "label": "Demo", "frame": [0.0, 0.0, 390.0, 844.0],
            "center": [195.0, 422.0],
            "children": [
                {"role": "Button", "label": "Log \"In\"", "frame": [20.0, 100.0, 100.0, 40.0], "center": [70.0, 120.0]},
                {"role": "TextField", "identifier": "email field", "value": "a@b.c", "frame": [20.5, 200.0, 300.0, 44.0], "enabled": false},
                {"role": "Other", "frame": [0.0, 300.0, 390.0, 100.0], "visible": false, "truncated": 7}
            ]
        })
    }

    #[test]
    fn compact_rendering_full_and_interactive() {
        let (s, st) = render_compact(&sample(), false, 100);
        assert_eq!(
            s,
            "Application \"Demo\" @195,422 390x844\n  Button \"Log \\\"In\\\"\" @70,120 100x40\n  TextField id=\"email field\" val=a@b.c @170.5,222 300x44 off\n  Other @195,350 390x100 hidden +7\n"
        );
        assert_eq!(
            st,
            RenderStats {
                shown: 4,
                not_interactive: 0,
                over_limit: 0
            }
        );

        let (s, st) = render_compact(&sample(), true, 100);
        assert_eq!(s.lines().count(), 2);
        assert!(s.starts_with("Button "), "{s}");
        assert_eq!(st.not_interactive, 2);

        let (s, st) = render_compact(&sample(), false, 2);
        assert_eq!(s.lines().count(), 2);
        assert_eq!(st.over_limit, 2);
        assert_eq!(render_compact(&Value::Null, false, 5).0, "");
    }

    #[test]
    fn state_tokens_round_trip() {
        let t = StateToken {
            tree: Some(0xabc),
            shot: Some(u64::MAX),
        };
        let e = t.encode();
        assert_eq!(e, "t0000000000000abc.sffffffffffffffff");
        assert_eq!(StateToken::parse(&e), t);
        let only = StateToken {
            tree: Some(1),
            shot: None,
        };
        assert_eq!(StateToken::parse(&only.encode()), only);
        assert_eq!(StateToken::parse("garbage"), StateToken::default());
        assert_eq!(StateToken::default().encode(), "none");
        assert_ne!(fnv64(&[b"ab", b"c"]), fnv64(&[b"a", b"bc"]));
        assert_eq!(fnv64(&[b"x"]), fnv64(&[b"x"]));
    }

    #[test]
    fn downscale_math() {
        assert_eq!(scaled_size(1170, 2532, 390), (390, 844));
        assert_eq!(scaled_size(1170, 2532, 585), (585, 1266));
        assert_eq!(scaled_size(100, 50, 400), (100, 50), "never upscales");
        assert_eq!(scaled_size(100, 50, 0), (100, 50), "0 = original");
        assert_eq!(scaled_size(1000, 1, 10), (10, 1), "height never 0");
        assert!(same_aspect(390, 844, 390.0, 844.0));
        assert!(same_aspect(1170, 2532, 390.0, 844.0));
        assert!(!same_aspect(2532, 1170, 390.0, 844.0), "rotated");
        assert!(!same_aspect(0, 0, 390.0, 844.0));
    }

    fn processed(w: u32, ow: u32) -> Processed {
        Processed {
            data: vec![],
            format: ImageFormat::Jpeg,
            width: w,
            height: 0,
            orig_width: ow,
            orig_height: 0,
            note: None,
        }
    }

    #[test]
    fn scale_notes() {
        let n = scale_note(&processed(390, 1170), Some((390.0, 844.0)));
        assert!(n.contains("1 image px = 1 device point"), "{n}");
        assert!(n.contains("scale 3.00x"), "{n}");
        let n = scale_note(&processed(585, 1170), Some((390.0, 844.0)));
        assert!(n.contains("0.6667 device points"), "{n}");
        let n = scale_note(&processed(1170, 1170), Some((390.0, 844.0)));
        assert!(n.contains("0.3333"), "{n}");
        let n = scale_note(&processed(585, 1170), None);
        assert!(
            n.contains("2.0000 screenshot px") && n.contains("unknown"),
            "{n}"
        );
        assert!(scale_note(&processed(0, 0), None).contains("unknown"));
    }
}
