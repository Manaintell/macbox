//! Describe renditions with the field names and values that Apple's
//! `/usr/bin/assetutil --info` prints, and compare a catalog against a saved
//! `assetutil --info` JSON dump. Field mappings were derived by joining 24,808
//! renditions from 65 `/System/Applications` catalogs on the digest (assetutil's
//! "SHA1Digest" is the SHA-256 of the rendition's CSI value block; verified 1:1).

use std::collections::{BTreeMap, HashMap};

use serde_json::{json, Map, Value};

use crate::car::{attr, attr_name, compression_name, idiom_name, Body, Catalog, Rendition};

pub fn asset_type(r: &Rendition) -> &'static str {
    match r.layout {
        1000 => "Data",
        1004 => "PackedImage",
        1009 => "Color",
        1010 => "MultiSized Image",
        1017 => "Vector Glyph",
        1019 => "IconImageStack",
        1020 => "IconGroup",
        1021 => "Named Gradient",
        9 => "Vector",
        _ if r.a(attr::PART) == 220 => "Icon Image",
        _ => "Image",
    }
}

/// Template rendering intent: CSI flags bits 3..5 (1 = template, 2 = automatic
/// i.e. Xcode "Default"; 3 is assumed to be "original" but was never observed).
/// Absent (0) for non-image renditions.
pub fn template_mode(flags: u32) -> Option<&'static str> {
    match (flags >> 3) & 7 {
        1 => Some("template"),
        2 => Some("automatic"),
        3 => Some("original"),
        _ => None,
    }
}

pub fn bitmap_colorspace(cs: u32) -> Option<&'static str> {
    Some(match cs & 0xf {
        0 => "generic",
        1 => "srgb",
        2 => "gray gamma 22",
        3 => "p3",
        4 => "extended srgb",
        5 => "extended linear srgb",
        6 => "extended gray",
        _ => return None,
    })
}

pub fn color_colorspace(cs: u32) -> Option<&'static str> {
    Some(match cs & 0xff {
        0 => "generic",
        1 => "srgb",
        2 => "gray gamma 22",
        3 => "p3",
        4 => "extended srgb",
        5 => "extended linear srgb",
        6 => "extended gray",
        _ => return None,
    })
}

fn encoding(pf: &str) -> Option<&'static str> {
    Some(match pf {
        "ARGB" => "ARGB",
        "GA8 " => "Gray",
        "RGBW" => "ARGB-16",
        "GA16" => "Gray-16",
        "JPEG" => "JPEG",
        "HEIF" => "HEIF",
        _ => return None,
    })
}

/// The renditions a layout-1003 internal link may point at (packed atlases),
/// keyed by their full key bytes.
pub fn link_target<'a>(cat: &'a Catalog, r: &Rendition) -> Option<&'a Rendition> {
    let l = r.link.as_ref()?;
    // Link key is a list of (attr, value) pairs; build KEYFORMAT-ordered key.
    cat.renditions.iter().find(|p| {
        p.layout == 1004
            && cat.key_format.iter().all(|a| {
                let want = l.key.iter().find(|(k, _)| *k as u32 == *a).map(|(_, v)| *v).unwrap_or(0);
                p.a(*a) == want
            })
    })
}

/// assetutil-style description of one rendition (only fields we can derive).
pub fn describe(cat: &Catalog, r: &Rendition) -> Map<String, Value> {
    let mut m = Map::new();
    let at = asset_type(r);
    m.insert("AssetType".into(), json!(at));
    let name = if r.layout == 1004 { Some(r.csi_name.clone()) } else { r.facet_name.clone() };
    if let Some(n) = name {
        m.insert("Name".into(), json!(n));
    }
    if let Some(id) = r.attr(attr::IDENTIFIER).filter(|v| *v != 0) {
        m.insert("NameIdentifier".into(), json!(id));
    }
    let s = r.a(attr::SCALE);
    if s != 0 {
        m.insert("Scale".into(), json!(s));
    }
    if cat.key_format.contains(&attr::IDIOM) {
        m.insert("Idiom".into(), json!(idiom_name(r.a(attr::IDIOM))));
    }
    let ap = r.a(attr::APPEARANCE);
    if ap != 0 {
        if let Some(n) = cat.appearances.get(&ap) {
            m.insert("Appearance".into(), json!(n));
        }
    }
    if at == "Icon Image" {
        m.insert("Icon Index".into(), json!(r.a(attr::DIMENSION2)));
    }
    if r.a(attr::DISPLAY_GAMUT) == 1 {
        m.insert("DisplayGamut".into(), json!("P3"));
    }
    if matches!(r.layout, 12 | 1003 | 1004 | 9 | 1019 | 1020) && !r.csi_name.is_empty() {
        m.insert("RenditionName".into(), json!(r.csi_name));
    }
    if at == "Image" {
        if let Some(t) = template_mode(r.flags) {
            m.insert("Template Mode".into(), json!(t));
        }
    }
    // Bitmap properties come from the linked atlas for internal references.
    let src = if r.layout == 1003 { link_target(cat, r).unwrap_or(r) } else { r };
    match &src.body {
        Body::Bitmap { compression, alpha_word, .. } => {
            m.insert("Compression".into(), json!(compression_name(*compression)));
            if let Some(e) = encoding(&src.pixel_format_name()) {
                m.insert("Encoding".into(), json!(e));
            }
            if let Some(c) = bitmap_colorspace(src.color_space) {
                m.insert("Colorspace".into(), json!(c));
            }
            let (w, h) = match &r.link {
                Some(l) if r.layout == 1003 => (l.w, l.h),
                _ => (r.width, r.height),
            };
            m.insert("PixelWidth".into(), json!(w));
            m.insert("PixelHeight".into(), json!(h));
            m.insert("Opaque".into(), json!(*alpha_word >= 2));
        }
        Body::Color { color_space, components } => {
            if let Some(c) = color_colorspace(*color_space) {
                m.insert("Colorspace".into(), json!(c));
            }
            m.insert("Color components".into(), json!(components));
        }
        Body::Raw { compressed, .. } if r.layout != 1017 => {
            if r.layout != 1000 {
                if let Some(c) = bitmap_colorspace(r.color_space) {
                    m.insert("Colorspace".into(), json!(c));
                }
            }
            if let Some(e) = encoding(&r.pixel_format_name()).filter(|e| *e == "JPEG" || *e == "HEIF") {
                // Dimensions live inside the JPEG/HEIF stream (CSI says 0x0).
                m.insert("Encoding".into(), json!(e));
            }
            if *compressed {
                m.insert("Compression".into(), json!("lzfse"));
            } else if r.layout == 1000 {
                m.insert("Compression".into(), json!("uncompressed"));
            }
        }
        Body::Multisize(list) => {
            let sizes: Vec<String> = list
                .iter()
                .map(|(w, h, i)| format!("{w}x{h} index:{i} idiom:{}", idiom_name(r.a(attr::IDIOM))))
                .collect();
            m.insert("Sizes".into(), json!(sizes));
        }
        _ => {}
    }
    m.insert("SHA1Digest".into(), json!(r.sha256));
    m.insert("SizeOnDisk".into(), json!(r.size));
    m
}

/// Fields checked against assetutil when both sides have them.
pub const COMPARED: &[&str] = &[
    "AssetType", "Name", "NameIdentifier", "Scale", "Idiom", "Appearance", "Icon Index", "DisplayGamut",
    "RenditionName", "Template Mode", "Compression", "Encoding", "Colorspace", "PixelWidth",
    "PixelHeight", "Opaque", "Color components", "Sizes", "SizeOnDisk",
];

#[derive(Default, Debug)]
pub struct Report {
    pub assetutil_renditions: usize,
    pub our_renditions: usize,
    pub unmatched_assetutil: usize,
    pub unmatched_ours: usize,
    /// field -> (agree, disagree, only-assetutil, only-ours)
    pub fields: BTreeMap<String, [usize; 4]>,
    pub examples: Vec<String>,
}

/// Compare against `assetutil --info` output (a JSON array whose first element
/// is the catalog header). Renditions are joined on the digest; when several
/// renditions share identical CSI bytes, each assetutil entry is paired with
/// the not-yet-used rendition that agrees on the most fields.
pub fn compare(cat: &Catalog, au: &Value) -> Report {
    let mut rep = Report::default();
    let arr = au.as_array().cloned().unwrap_or_default();
    let entries: Vec<&Map<String, Value>> = arr.iter().skip(1).filter_map(|v| v.as_object()).collect();
    rep.assetutil_renditions = entries.len();
    rep.our_renditions = cat.renditions.len();
    let ours: Vec<Map<String, Value>> = cat.renditions.iter().map(|r| describe(cat, r)).collect();
    let mut by_sha: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, o) in ours.iter().enumerate() {
        by_sha.entry(o["SHA1Digest"].as_str().unwrap().to_string()).or_default().push(i);
    }
    // Prefer agreement, penalise fields present on only one side, so that
    // renditions with identical CSI bytes under different keys pair correctly.
    let score = |a: &Map<String, Value>, o: &Map<String, Value>| -> i64 {
        COMPARED
            .iter()
            .map(|f| match (a.get(*f), o.get(*f)) {
                (Some(x), Some(y)) if same(x, y) => 4,
                (Some(_), Some(_)) => -4,
                (None, None) => 0,
                _ => -1,
            })
            .sum()
    };
    for a in &entries {
        let sha = a.get("SHA1Digest").and_then(|v| v.as_str()).unwrap_or("");
        let Some(cands) = by_sha.get_mut(sha) else {
            rep.unmatched_assetutil += 1;
            continue;
        };
        if cands.is_empty() {
            rep.unmatched_assetutil += 1;
            continue;
        }
        let (pos, _) = cands.iter().enumerate().rev().max_by_key(|(_, i)| score(a, &ours[**i])).unwrap();
        let o = &ours[cands.remove(pos)];
        for f in COMPARED {
            let e = rep.fields.entry(f.to_string()).or_default();
            match (a.get(*f), o.get(*f)) {
                (Some(x), Some(y)) if same(x, y) => e[0] += 1,
                (Some(x), Some(y)) => {
                    e[1] += 1;
                    if rep.examples.len() < 40 {
                        rep.examples.push(format!("{f}: assetutil {x} vs ours {y} ({})", a.get("Name").cloned().unwrap_or_default()));
                    }
                }
                (Some(_), None) => e[2] += 1,
                (None, Some(_)) => e[3] += 1,
                _ => {}
            }
        }
    }
    rep.unmatched_ours = by_sha.values().map(|v| v.len()).sum();
    rep
}

pub fn attr_map(r: &Rendition) -> Map<String, Value> {
    r.key.iter().filter(|(_, v)| *v != 0).map(|(k, v)| (attr_name(*k), json!(v))).collect()
}

/// JSON equality with numeric tolerance (assetutil prints float components
/// through a different formatter).
pub fn same(x: &Value, y: &Value) -> bool {
    match (x, y) {
        (Value::Number(a), Value::Number(b)) => (a.as_f64().unwrap_or(0.0) - b.as_f64().unwrap_or(0.0)).abs() < 1e-9,
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(p, q)| same(p, q)),
        _ => x == y,
    }
}
