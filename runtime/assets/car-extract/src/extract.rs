//! Install-time conversion of an `Assets.car` into loose files.
//!
//! Output (written into an app's resource directory, `--out <dir>`):
//!
//! ```text
//! <dir>/<name>.png, <name>@2x.png, <name>@3x.png        any-appearance, universal/mac idiom
//! <dir>/<name>~iphone.png, <name>@2x~ipad.png ...       idiom-specific (UIKit naming)
//! <dir>/macbox-assets/index.plist                       every image/colour/data asset (shim input)
//! <dir>/macbox-assets/colors.json                       same colours, JSON
//! <dir>/macbox-assets/manifest.json                     every rendition with its key (debugging)
//! <dir>/macbox-assets/img/<appearance>/<name>@Nx[~idiom].png   all bitmap variants incl. dark
//! <dir>/macbox-assets/vector/<file>.pdf|.svg            vector renditions, pass-through
//! <dir>/macbox-assets/data/<name>                       NSDataAsset payloads
//! ```
//!
//! Top-level loose files are what Cocotron's `+[NSImage imageNamed:]`
//! (`-[NSBundle pathForImageResource:]`) can already find without any shim.
//! Everything else needs the macbox-assets shim (runtime/assets/shim).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::assetutil::{asset_type, template_mode};
use crate::car::{attr, idiom_name, Body, Catalog, Rendition};
use crate::codec::{self, Image};
use crate::{err, Result};

/// Normalised appearance tag: "any", "light", "dark", "any-hc", "dark-hc",
/// "tinted" or the raw name.
pub fn appearance_tag(cat: &Catalog, r: &Rendition) -> String {
    let id = r.a(attr::APPEARANCE);
    if id == 0 {
        return "any".into();
    }
    let n = cat.appearances.get(&id).cloned().unwrap_or_default();
    let hc = n.contains("Accessibility") || n.contains("HighContrast");
    let base = if n.contains("Dark") {
        "dark"
    } else if n.contains("Light") || n.ends_with("Aqua") {
        "light"
    } else if n.contains("Tint") {
        "tinted"
    } else if n.ends_with("System") || n.ends_with("Any") {
        "any"
    } else {
        return n;
    };
    if hc { format!("{base}-hc") } else { base.into() }
}

fn idiom_suffix(idiom: u16) -> &'static str {
    match idiom {
        1 => "~iphone",
        2 => "~ipad",
        3 => "~tv",
        4 => "~car",
        5 => "~watch",
        7 => "~mac",
        8 => "~vision",
        _ => "",
    }
}

fn scale_suffix(scale: u16) -> String {
    if scale <= 1 { String::new() } else { format!("@{scale}x") }
}

/// sRGB transfer functions (for Display P3 -> sRGB conversion; both use the
/// sRGB curve). Extended values keep their sign.
fn srgb_to_lin(v: f64) -> f64 {
    let a = v.abs();
    let l = if a <= 0.04045 { a / 12.92 } else { ((a + 0.055) / 1.055).powf(2.4) };
    l.copysign(v)
}
fn lin_to_srgb(v: f64) -> f64 {
    let a = v.abs();
    let s = if a <= 0.0031308 { a * 12.92 } else { 1.055 * a.powf(1.0 / 2.4) - 0.055 };
    s.copysign(v)
}

/// Colour -> sRGB-encoded RGBA (what `colorWithRed:green:blue:alpha:` /
/// `colorWithCalibratedRed:` expect on Darling, which has no colour management).
pub fn to_srgb(space: u32, c: &[f64]) -> [f64; 4] {
    let s = space & 0xff;
    match (s, c.len()) {
        // Gray: macOS's own NSColor converts gray-gamma-2.2 components to the
        // same sRGB value (checked: InkColor 0.2 -> 0.2 in the pixel/colour oracle).
        (2 | 6, 2) => [c[0], c[0], c[0], c[1]],
        (3, 4) => {
            // Display P3 (D65) -> sRGB: linearise, matrix, re-encode.
            let (r, g, b) = (srgb_to_lin(c[0]), srgb_to_lin(c[1]), srgb_to_lin(c[2]));
            let rr = 1.224_940_2 * r - 0.224_940_2 * g;
            let gg = -0.042_056_95 * r + 1.042_056_95 * g;
            let bb = -0.019_637_55 * r - 0.078_636_05 * g + 1.098_273_6 * b;
            // Clamped like macOS's colorUsingColorSpace:sRGB (oracle: P3 red -> 1,0,0).
            let cl = |v: f64| lin_to_srgb(v).clamp(0.0, 1.0);
            [cl(rr), cl(gg), cl(bb), c[3]]
        }
        (5, 4) => [lin_to_srgb(c[0]), lin_to_srgb(c[1]), lin_to_srgb(c[2]), c[3]],
        (_, 4) => [c[0], c[1], c[2], c[3]],
        (_, 2) => [c[0], c[0], c[0], c[1]],
        _ => [0.0, 0.0, 0.0, 1.0],
    }
}

pub fn color_space_name(space: u32) -> &'static str {
    crate::assetutil::color_colorspace(space).unwrap_or("unknown")
}

#[derive(Default, Debug)]
pub struct Stats {
    pub renditions: usize,
    pub images_written: usize,
    pub loose_written: usize,
    pub colors: usize,
    pub vectors: usize,
    pub data: usize,
    pub skipped: BTreeMap<String, usize>,
    pub failed: Vec<String>,
}

pub struct Options {
    /// Do not overwrite loose files that already exist in the bundle.
    pub keep_existing: bool,
    /// Write top-level loose files (otherwise only macbox-assets/).
    pub loose: bool,
    /// Prefer this idiom for un-suffixed loose files: 7 (mac) or 1 (phone).
    pub primary_idiom: u16,
}

impl Default for Options {
    fn default() -> Self {
        Options { keep_existing: true, loose: true, primary_idiom: 7 }
    }
}

/// Rank for picking one rendition among several with the same
/// (name, idiom, scale, appearance): sRGB gamut, no localisation, layout
/// direction 0 or 5 (left-to-right), larger bitmap.
fn rank(r: &Rendition) -> (u16, u16, u16, u16, i64) {
    let dir = r.a(attr::DIRECTION);
    let gw = r.a(attr::GLYPH_WEIGHT);
    let gs = r.a(attr::GLYPH_SIZE);
    (
        // SF-symbol rasterisations: Regular weight, Medium size, smallest point size.
        u16::from(gw != 0 && gw != 4) + u16::from(gs != 0 && gs != 2) + r.a(attr::DIMENSION2).min(1) * u16::from(gw != 0),
        r.a(attr::DISPLAY_GAMUT),
        u16::from(r.a(attr::LOCALIZATION) != 0),
        u16::from(dir != 0 && dir != 5),
        -((r.width * r.height) as i64),
    )
}

pub fn extract(cat: &Catalog, out: &Path, opts: &Options) -> Result<Stats> {
    let mut st = Stats { renditions: cat.renditions.len(), ..Default::default() };
    let base = out.join("macbox-assets");
    fs::create_dir_all(&base).map_err(|e| err(format!("{}: {e}", base.display())))?;

    // Decoded packed atlases (layout 1004), by rendition index.
    let mut atlas: BTreeMap<usize, Image> = BTreeMap::new();
    let mut decode_atlas = |i: usize, st: &mut Stats| -> Option<Image> {
        if let Some(im) = atlas.get(&i) {
            return Some(im.clone());
        }
        match codec::decode_rgba(&cat.renditions[i]) {
            Ok(im) => {
                atlas.insert(i, im.clone());
                Some(im)
            }
            Err(e) => {
                st.failed.push(format!("{}: {e}", cat.renditions[i].csi_name));
                None
            }
        }
    };

    // Group image renditions by (name, idiom, scale, appearance).
    let mut groups: BTreeMap<(String, u16, u16, String), Vec<usize>> = BTreeMap::new();
    let mut manifest = Vec::new();
    let mut colors: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    let mut images_index: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut data_index: BTreeMap<String, Value> = BTreeMap::new();

    for (i, r) in cat.renditions.iter().enumerate() {
        let at = asset_type(r);
        let name = r.facet_name.clone().unwrap_or_else(|| r.csi_name.clone());
        let app = appearance_tag(cat, r);
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        m.insert("type".into(), json!(at));
        m.insert("key".into(), Value::Object(crate::assetutil::attr_map(r)));
        m.insert("appearance".into(), json!(app));
        m.insert("idiom".into(), json!(idiom_name(r.a(attr::IDIOM))));
        m.insert("scale".into(), json!(r.a(attr::SCALE)));
        m.insert("layout".into(), json!(r.layout));
        m.insert("sha256".into(), json!(r.sha256));
        match (at, &r.body) {
            ("Color", Body::Color { color_space, components }) => {
                st.colors += 1;
                let srgb = to_srgb(*color_space, components);
                let entry = json!({
                    "space": color_space_name(*color_space),
                    "components": components,
                    "srgb": srgb,
                });
                let mut key = app.clone();
                let idiom = r.a(attr::IDIOM);
                if idiom != 0 {
                    key = format!("{key}{}", idiom_suffix(idiom));
                }
                // Several renditions can share name/appearance/idiom (e.g. sRGB and P3
                // display-gamut variants): keep the sRGB-gamut one, as for images.
                let slot = colors.entry(name.clone()).or_default();
                let gamut = r.a(attr::DISPLAY_GAMUT);
                if gamut == 0 || !slot.contains_key(&key) {
                    slot.insert(key, entry);
                }
            }
            ("Image" | "Icon Image", _) if r.layout == 12 || r.layout == 1003 => {
                groups
                    .entry((name.clone(), r.a(attr::IDIOM), r.a(attr::SCALE).max(1), app.clone()))
                    .or_default()
                    .push(i);
            }
            ("Vector" | "Vector Glyph", Body::Raw { compressed, data }) => {
                let bytes = if *compressed {
                    let mut o = Vec::new();
                    lzfse_rust::decode_bytes(data, &mut o).map_err(|e| err(format!("lzfse: {e}")))?;
                    o
                } else {
                    data.clone()
                };
                let ext = match r.pixel_format_name().as_str() {
                    "PDF " => "pdf",
                    "SVG " => "svg",
                    _ => "bin",
                };
                let rel = format!("vector/{}-{}.{ext}", sanitize(&name), &r.sha256[..10]);
                write(&base.join(&rel), &bytes)?;
                st.vectors += 1;
                m.insert("file".into(), json!(format!("macbox-assets/{rel}")));
                if at == "Vector" {
                    images_index.entry(name.clone()).or_default().push(json!({
                        "file": format!("macbox-assets/{rel}"), "scale": 0, "idiom": idiom_name(r.a(attr::IDIOM)),
                        "appearance": app, "vector": true,
                        "template": template_mode(r.flags) == Some("template"),
                    }));
                }
            }
            ("Data", Body::Raw { compressed, data }) => {
                let bytes = if *compressed {
                    let mut o = Vec::new();
                    lzfse_rust::decode_bytes(data, &mut o).map_err(|e| err(format!("lzfse: {e}")))?;
                    o
                } else {
                    data.clone()
                };
                let rel = format!("data/{}", sanitize(&name));
                write(&base.join(&rel), &bytes)?;
                st.data += 1;
                data_index.insert(name.clone(), json!({"file": format!("macbox-assets/{rel}"), "uti": r.csi_name}));
                m.insert("file".into(), json!(format!("macbox-assets/{rel}")));
            }
            (t, _) => {
                *st.skipped.entry(t.to_string()).or_default() += 1;
            }
        }
        manifest.push(Value::Object(m));
    }

    // Images: decode the chosen rendition of every group.
    let mut written_loose: BTreeMap<String, (u16, u16)> = BTreeMap::new(); // loose name -> (idiom rank, scale)
    for ((name, idiom, scale, app), mut idx) in groups {
        idx.sort_by_key(|i| rank(&cat.renditions[*i]));
        let i = idx[0];
        let r = &cat.renditions[i];
        // Original JPEG/HEIF data (CSI pixel format JPEG/HEIF, DWAR body): pass through.
        if let Body::Raw { compressed, data } = &r.body {
            let ext = match r.pixel_format_name().as_str() {
                "JPEG" => "jpg",
                "HEIF" => "heic",
                _ => "bin",
            };
            let bytes = if *compressed {
                let mut o = Vec::new();
                lzfse_rust::decode_bytes(data, &mut o).map_err(|e| err(format!("lzfse: {e}")))?;
                o
            } else {
                data.clone()
            };
            let fname = format!("{}{}{}.{ext}", sanitize(&name), scale_suffix(scale), idiom_suffix(idiom));
            let rel = format!("img/{app}/{fname}");
            write(&base.join(&rel), &bytes)?;
            st.images_written += 1;
            images_index.entry(name.clone()).or_default().push(json!({
                "file": format!("macbox-assets/{rel}"), "scale": scale, "idiom": idiom_name(idiom),
                "appearance": app, "template": false,
            }));
            continue;
        }
        let img = if r.layout == 1003 {
            let Some(l) = &r.link else {
                st.failed.push(format!("{name}: internal reference without link"));
                continue;
            };
            let Some(t) = crate::assetutil::link_target(cat, r) else {
                st.failed.push(format!("{name}: link target not found"));
                continue;
            };
            let ti = cat.renditions.iter().position(|p| std::ptr::eq(p, t)).unwrap();
            let Some(a) = decode_atlas(ti, &mut st) else { continue };
            match codec::crop(&a, l.x as usize, l.y as usize, l.w as usize, l.h as usize) {
                Ok(im) => im,
                Err(e) => {
                    st.failed.push(format!("{name}: {e}"));
                    continue;
                }
            }
        } else {
            match codec::decode_rgba(r) {
                Ok(im) => im,
                Err(e) => {
                    st.failed.push(format!("{name}: {e}"));
                    continue;
                }
            }
        };
        let png = codec::encode_png(&img)?;
        let fname = format!("{}{}{}.png", sanitize(&name), scale_suffix(scale), idiom_suffix(idiom));
        let rel = format!("img/{app}/{fname}");
        write(&base.join(&rel), &png)?;
        st.images_written += 1;
        let template = template_mode(r.flags) == Some("template");
        images_index.entry(name.clone()).or_default().push(json!({
            "file": format!("macbox-assets/{rel}"), "scale": scale, "idiom": idiom_name(idiom),
            "appearance": app, "width": img.width, "height": img.height, "template": template,
        }));

        // Top-level loose files: any-appearance only (imageNamed: has no
        // appearance in its file naming). Un-suffixed name.png comes from the
        // primary idiom, else universal, else any other idiom.
        if opts.loose && (app == "any" || app == "light") {
            let mut targets = vec![format!("{}{}{}.png", name, scale_suffix(scale), idiom_suffix(idiom))];
            if idiom != 0 {
                targets.push(format!("{}{}.png", name, scale_suffix(scale)));
            }
            for t in targets {
                if t.contains('/') {
                    continue;
                }
                let pri = if !t.contains('~') {
                    match idiom {
                        0 => 1,
                        x if x == opts.primary_idiom => 0,
                        _ => 2,
                    }
                } else {
                    0
                } + if app == "light" { 10 } else { 0 };
                if let Some((p, _)) = written_loose.get(&t) {
                    if *p <= pri {
                        continue;
                    }
                }
                let path = out.join(&t);
                if opts.keep_existing && path.exists() && !written_loose.contains_key(&t) {
                    continue;
                }
                write(&path, &png)?;
                written_loose.insert(t, (pri, scale));
            }
        }
    }
    st.loose_written = written_loose.len();

    // Color index and image index.
    let mut cj = Map::new();
    for (k, v) in &colors {
        cj.insert(k.clone(), Value::Object(v.clone()));
    }
    write(&base.join("colors.json"), serde_json::to_string_pretty(&Value::Object(cj.clone())).unwrap().as_bytes())?;
    let index = json!({
        "format": 1,
        "generator": concat!("car-extract ", env!("CARGO_PKG_VERSION")),
        "colors": Value::Object(cj),
        "images": images_index,
        "data": data_index,
    });
    write(&base.join("index.plist"), to_plist(&index).as_bytes())?;
    write(&base.join("manifest.json"), serde_json::to_string_pretty(&json!({
        "platform": cat.header.platform,
        "platform_version": cat.header.platform_version,
        "appearances": cat.appearances,
        "renditions": manifest,
    })).unwrap().as_bytes())?;
    Ok(st)
}

fn sanitize(n: &str) -> String {
    n.chars().map(|c| if c == '/' || c == '\0' { '_' } else { c }).collect()
}

fn write(p: &Path, b: &[u8]) -> Result<()> {
    if let Some(d) = p.parent() {
        fs::create_dir_all(d).map_err(|e| err(format!("{}: {e}", d.display())))?;
    }
    fs::write(p, b).map_err(|e| err(format!("{}: {e}", p.display())))
}

/// XML property list (parsed on Darling by `+[NSDictionary dictionaryWithContentsOfFile:]`).
pub fn to_plist(v: &Value) -> String {
    fn esc(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }
    fn go(v: &Value, ind: usize, o: &mut String) {
        let pad = "\t".repeat(ind);
        match v {
            Value::Null => o.push_str(&format!("{pad}<string></string>\n")),
            Value::Bool(b) => o.push_str(&format!("{pad}<{}/>\n", if *b { "true" } else { "false" })),
            Value::Number(n) => {
                if n.is_i64() || n.is_u64() {
                    o.push_str(&format!("{pad}<integer>{n}</integer>\n"))
                } else {
                    o.push_str(&format!("{pad}<real>{}</real>\n", n.as_f64().unwrap()))
                }
            }
            Value::String(s) => o.push_str(&format!("{pad}<string>{}</string>\n", esc(s))),
            Value::Array(a) => {
                o.push_str(&format!("{pad}<array>\n"));
                for x in a {
                    go(x, ind + 1, o);
                }
                o.push_str(&format!("{pad}</array>\n"));
            }
            Value::Object(m) => {
                o.push_str(&format!("{pad}<dict>\n"));
                for (k, x) in m {
                    o.push_str(&format!("{pad}\t<key>{}</key>\n", esc(k)));
                    go(x, ind + 1, o);
                }
                o.push_str(&format!("{pad}</dict>\n"));
            }
        }
    }
    let mut o = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n");
    go(v, 0, &mut o);
    o.push_str("</plist>\n");
    o
}

pub fn default_out(car: &Path) -> PathBuf {
    car.parent().map(Path::to_path_buf).unwrap_or_default()
}
