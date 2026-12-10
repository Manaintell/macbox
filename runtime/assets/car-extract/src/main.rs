//! car-extract CLI. See runtime/assets/README.md.

use std::fs;
use std::path::{Path, PathBuf};

use car_extract::{assetutil, car, codec, err, extract, writer, Result};
use serde_json::json;

const USAGE: &str = "usage:
  car-extract info    <Assets.car>                      assetutil-style JSON (header + every rendition)
  car-extract verify  <Assets.car> <assetutil.json>     compare with `assetutil --info` output
  car-extract extract <Assets.car> <out-dir> [--primary-idiom mac|phone|pad] [--no-loose] [--overwrite]
  car-extract build   <spec.json> <out.car>             write a test catalog (images + colours)
  car-extract fixtures <dir>                            write test PNGs + spec.json used by the test apps
  car-extract check   <Assets.car>                      decode every bitmap rendition, counts per codec
  car-extract pngdiff <a.png> <b.png>                   pixel comparison (JSON)
  car-extract dump    <Assets.car>                      one line per rendition (debugging)
  car-extract raw     <Assets.car>                      one JSON object per rendition (debugging, oracle driver)";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Err(e) = run(&args) {
        eprintln!("car-extract: {e}");
        std::process::exit(1);
    }
}

fn read(p: &str) -> Result<Vec<u8>> {
    fs::read(p).map_err(|e| err(format!("{p}: {e}")))
}

fn arg(a: &[String], i: usize) -> Result<&str> {
    a.get(i).map(String::as_str).ok_or_else(|| err(USAGE))
}

fn run(a: &[String]) -> Result<()> {
    match a.get(1).map(String::as_str).unwrap_or("") {
        "info" => {
            let c = car::parse(&read(arg(a, 2)?)?)?;
            let h = &c.header;
            let mut out = vec![json!({
                "CoreUIVersion": h.coreui_version, "StorageVersion": h.storage_version,
                "MainVersion": h.main_version, "AssetStorageVersion": h.version_string,
                "SchemaVersion": h.schema_version, "Platform": h.platform, "PlatformVersion": h.platform_version,
                "Authoring Tool": h.authoring_tool, "Timestamp": h.timestamp,
                "Key Format": c.key_format.iter().map(|k| car::attr_name(*k)).collect::<Vec<_>>(),
                "Appearances": c.appearances.iter().map(|(k, v)| (v.clone(), json!(k))).collect::<serde_json::Map<_, _>>(),
            })];
            for r in &c.renditions {
                let mut d = assetutil::describe(&c, r);
                d.insert("Key".into(), serde_json::Value::Object(assetutil::attr_map(r)));
                out.push(serde_json::Value::Object(d));
            }
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
        }
        "verify" => {
            let c = car::parse(&read(arg(a, 2)?)?)?;
            let au: serde_json::Value = serde_json::from_slice(&read(arg(a, 3)?)?).map_err(|e| err(e.to_string()))?;
            let rep = assetutil::compare(&c, &au);
            let ok = rep.unmatched_assetutil == 0 && rep.unmatched_ours == 0 && rep.fields.values().all(|v| v[1] == 0);
            println!("{}", json!({"ok": ok, "assetutil": rep.assetutil_renditions, "ours": rep.our_renditions,
                "unmatched_assetutil": rep.unmatched_assetutil, "unmatched_ours": rep.unmatched_ours,
                "fields": rep.fields, "examples": rep.examples}));
            if !ok {
                std::process::exit(2);
            }
        }
        "extract" => {
            let c = car::parse(&read(arg(a, 2)?)?)?;
            let out = PathBuf::from(arg(a, 3)?);
            let mut o = extract::Options::default();
            let mut i = 4;
            while i < a.len() {
                match a[i].as_str() {
                    "--no-loose" => o.loose = false,
                    "--overwrite" => o.keep_existing = false,
                    "--primary-idiom" => {
                        i += 1;
                        o.primary_idiom = match arg(a, i)? {
                            "mac" => 7,
                            "phone" | "iphone" => 1,
                            "pad" | "ipad" => 2,
                            x => return Err(err(format!("unknown idiom {x}"))),
                        }
                    }
                    x => return Err(err(format!("unknown option {x}\n{USAGE}"))),
                }
                i += 1;
            }
            let st = extract::extract(&c, &out, &o)?;
            println!("{}", json!({"renditions": st.renditions, "images": st.images_written, "loose": st.loose_written,
                "colors": st.colors, "vectors": st.vectors, "data": st.data, "skipped": st.skipped,
                "failed": st.failed.len(), "failures": st.failed}));
        }
        "build" => {
            let sp = arg(a, 2)?;
            let spec: writer::Spec = serde_json::from_slice(&read(sp)?).map_err(|e| err(format!("{sp}: {e}")))?;
            let base = Path::new(sp).parent().unwrap_or(Path::new("."));
            let car = writer::build(&spec, base)?;
            fs::write(arg(a, 3)?, &car).map_err(|e| err(e.to_string()))?;
            println!("{}", json!({"bytes": car.len(), "images": spec.images.len(), "colors": spec.colors.len()}));
        }
        "fixtures" => fixtures(Path::new(arg(a, 2)?))?,
        "pngdiff" => {
            let x = codec::decode_png(&read(arg(a, 2)?)?)?;
            let y = codec::decode_png(&read(arg(a, 3)?)?)?;
            if x.width != y.width || x.height != y.height {
                println!("{}", json!({"size_mismatch": [[x.width, x.height], [y.width, y.height]]}));
                return Ok(());
            }
            // Alpha everywhere; colour only where both alphas >= 32 (straight
            // colour is ill-conditioned at low alpha).
            let (mut amax, mut cmax, mut csum, mut cn, mut exact) = (0i32, 0i32, 0f64, 0usize, 0usize);
            for (p, q) in x.rgba.chunks_exact(4).zip(y.rgba.chunks_exact(4)) {
                amax = amax.max((p[3] as i32 - q[3] as i32).abs());
                exact += usize::from(p == q);
                if p[3] >= 32 && q[3] >= 32 {
                    for c in 0..3 {
                        let d = (p[c] as i32 - q[c] as i32).abs();
                        cmax = cmax.max(d);
                        csum += d as f64;
                        cn += 1;
                    }
                }
            }
            println!("{}", json!({"w": x.width, "h": x.height, "alpha_max": amax, "color_max": cmax,
                "color_mean": if cn > 0 { csum / cn as f64 } else { 0.0 }, "exact_pixels": exact, "pixels": x.width * x.height}));
        }
        "check" => {
            // Decode every MLEC bitmap rendition (including packed atlases); counts per codec.
            let c = car::parse(&read(arg(a, 2)?)?)?;
            let mut ok: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
            let mut errs = Vec::new();
            for r in &c.renditions {
                if let Some(comp) = r.compression() {
                    let e = ok.entry(car::compression_name(comp)).or_default();
                    match codec::decode_rgba(r) {
                        Ok(_) => e.0 += 1,
                        Err(x) => {
                            e.1 += 1;
                            errs.push(format!("{}: {x}", r.csi_name));
                        }
                    }
                }
            }
            println!("{}", json!({"decoded": ok.iter().map(|(k, v)| (k.clone(), json!({"ok": v.0, "failed": v.1}))).collect::<serde_json::Map<_, _>>(), "errors": errs}));
        }
        "raw" => {
            // One JSON object per rendition (all key attributes, CSI fields, TLVs, body summary).
            let c = car::parse(&read(arg(a, 2)?)?)?;
            for r in &c.renditions {
                let body = match &r.body {
                    car::Body::Bitmap { compression, alpha_word, .. } => json!({"t": "MLEC", "c": compression, "a": alpha_word}),
                    car::Body::Raw { compressed, data } => json!({"t": "DWAR", "z": compressed, "n": data.len()}),
                    car::Body::Color { color_space, components } => json!({"t": "COLR", "cs": color_space, "v": components}),
                    car::Body::Multisize(l) => json!({"t": "SISM", "l": l}),
                    car::Body::Other { tag, data } => json!({"t": tag, "n": data.len()}),
                    car::Body::None => json!({"t": "none"}),
                };
                let key: serde_json::Map<String, serde_json::Value> = r.key.iter().map(|(k, v)| (car::attr_name(*k), json!(v))).collect();
                let tl: Vec<serde_json::Value> = r.tlvs.iter().map(|(t, d)| json!([t, d.iter().map(|b| format!("{b:02x}")).collect::<String>()])).collect();
                println!("{}", json!({"facet": r.facet_name, "key": key, "layout": r.layout, "flags": r.flags, "w": r.width, "h": r.height,
                    "scale": r.scale_x100, "pf": r.pixel_format_name(), "cs": r.color_space, "name": r.csi_name, "tlv": tl, "body": body,
                    "sha": r.sha256, "size": r.size, "link": r.link.as_ref().map(|l| (l.x, l.y, l.w, l.h, l.layout, l.key.clone()))}));
            }
        }
        "dump" => {
            let c = car::parse(&read(arg(a, 2)?)?)?;
            println!("keyformat {:?}", c.key_format.iter().map(|x| car::attr_name(*x)).collect::<Vec<_>>());
            println!("appearances {:?}", c.appearances);
            for r in &c.renditions {
                let key: Vec<String> = r.key.iter().filter(|(_, v)| *v != 0).map(|(k, v)| format!("{}={}", car::attr_name(*k), v)).collect();
                let body = match &r.body {
                    car::Body::Bitmap { compression, alpha_word, data } => format!("MLEC c={compression} a={alpha_word} {}B", data.len()),
                    car::Body::Raw { compressed, data } => format!("DWAR z={compressed} {}B", data.len()),
                    car::Body::Color { color_space, components } => format!("COLR cs={color_space} {components:?}"),
                    car::Body::Multisize(l) => format!("SISM {l:?}"),
                    car::Body::Other { tag, data } => format!("{tag} {}B", data.len()),
                    car::Body::None => "none".into(),
                };
                println!("{} | {} | L{} f={:#x} {}x{} s{} pf={} cs={} | {} | {} | {}",
                    r.facet_name.clone().unwrap_or_default(), key.join(","), r.layout, r.flags, r.width, r.height,
                    r.scale_x100, r.pixel_format_name(), r.color_space, r.csi_name, body, &r.sha256[..12]);
            }
        }
        _ => return Err(err(USAGE)),
    }
    Ok(())
}

/// Test fixtures for the AppKit/UIKit test apps: distinct, easy-to-spot
/// images per scale / idiom / appearance, plus colours.
fn fixtures(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).map_err(|e| err(e.to_string()))?;
    // (r,g,b) for the disc; `bars` white bars encode which variant was chosen.
    let mk = |name: &str, pt: usize, scale: usize, rgb: [u8; 3], bars: usize, ring: bool| -> Result<()> {
        let s = pt * scale;
        let mut px = vec![0u8; s * s * 4];
        let c = s as f64 / 2.0;
        for y in 0..s {
            for x in 0..s {
                let (dx, dy) = (x as f64 + 0.5 - c, y as f64 + 0.5 - c);
                let d = (dx * dx + dy * dy).sqrt();
                let i = (y * s + x) * 4;
                if d <= c - 0.5 {
                    let mut col = [rgb[0], rgb[1], rgb[2], 255];
                    // bars across the middle
                    let bw = s / 16;
                    for b in 0..bars {
                        let x0 = s / 4 + b * 2 * bw;
                        if x >= x0 && x < x0 + bw && y > s / 3 && y < 2 * s / 3 {
                            col = [255, 255, 255, 255];
                        }
                    }
                    if ring && d > c - 0.5 - s as f64 / 12.0 {
                        col = [0, 0, 0, 255];
                    }
                    px[i..i + 4].copy_from_slice(&col);
                }
            }
        }
        let png = codec::encode_png(&codec::Image { width: s, height: s, rgba: px, gray: false })?;
        fs::write(dir.join(name), png).map_err(|e| err(e.to_string()))
    };
    // Logo: 1x red 1 bar, 2x green 2 bars, 3x blue 3 bars (scale selection visible)
    mk("logo.png", 48, 1, [220, 40, 40], 1, false)?;
    mk("logo@2x.png", 48, 2, [40, 170, 60], 2, false)?;
    mk("logo@3x.png", 48, 3, [40, 80, 220], 3, false)?;
    // Badge: light orange / dark purple, 2x only
    mk("badge-light@2x.png", 40, 2, [250, 150, 20], 1, true)?;
    mk("badge-dark@2x.png", 40, 2, [120, 40, 200], 2, true)?;
    // Device: phone teal vs pad magenta (2x)
    mk("device~iphone@2x.png", 40, 2, [0, 160, 160], 1, false)?;
    mk("device~ipad@2x.png", 40, 2, [200, 0, 160], 2, false)?;
    // Glyph: template (black disc, tinted at draw time)
    mk("glyph@2x.png", 32, 2, [0, 0, 0], 0, false)?;
    let spec = |platform: &str| {
        json!({
            "platform": platform,
            "images": [
                {"name": "Logo", "file": "logo.png", "scale": 1},
                {"name": "Logo", "file": "logo@2x.png", "scale": 2},
                {"name": "Logo", "file": "logo@3x.png", "scale": 3},
                {"name": "Badge", "file": "badge-light@2x.png", "scale": 2},
                {"name": "Badge", "file": "badge-dark@2x.png", "scale": 2, "appearance": "dark"},
                {"name": "Device", "file": "device~iphone@2x.png", "scale": 2, "idiom": "phone"},
                {"name": "Device", "file": "device~ipad@2x.png", "scale": 2, "idiom": "pad"},
                {"name": "Glyph", "file": "glyph@2x.png", "scale": 2, "template": true}
            ],
            "colors": [
                {"name": "BrandColor", "components": [0.10, 0.45, 0.90, 1.0]},
                {"name": "BrandColor", "components": [1.0, 0.62, 0.04, 1.0], "appearance": "dark"},
                {"name": "WideColor", "space": "p3", "components": [1.0, 0.0, 0.0, 1.0]},
                {"name": "InkColor", "space": "gray", "components": [0.2, 1.0]}
            ]
        })
    };
    for (f, p) in [("spec-ios.json", "ios"), ("spec-macos.json", "macosx")] {
        fs::write(dir.join(f), serde_json::to_string_pretty(&spec(p)).unwrap()).map_err(|e| err(e.to_string()))?;
    }
    println!("{}", json!({"dir": dir.display().to_string(), "files": 10}));
    Ok(())
}
