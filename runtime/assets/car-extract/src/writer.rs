//! Test-catalog writer: image sets (any/light/dark, idioms, 1x/2x/3x, template
//! intent) and named colours, as `actool` would compile them.
//!
//! Extends the AppIcon-only writer in `crates/macbox-publish/src/car.rs` (same
//! repository, MIT OR Apache-2.0) to image and colour assets. The CSI shapes
//! are copied from Apple-built catalogs read in place on macOS 26.7 (see
//! runtime/assets/README.md, "Writer provenance"):
//!
//! * image: element 85, part 181, layout 12, flags bits 3..5 = 2 (automatic) or
//!   1 (template), `BGRA` premultiplied, colour space 1 (sRGB), TLVs
//!   1001/1003/1004/1006/1007, `MLEC` body (alpha word 1, compression 4 =
//!   lzfse, `KCBC` chunks), rows padded to 32 bytes;
//! * colour: element 85, part 217, layout 1009, CSI scale 0 and size 0x0,
//!   TLVs 1004 = (0, 0) and 1006 = 1, body `RLOC u32 1, u32 space, u32 n, n x f64`.
//!
//! Not produced: packed atlases / internal links, deepmap2, P3 gamut
//! duplicates, vectors. Catalogs written here are for tests only.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::bom::BomBuilder;
use crate::codec;
use crate::{err, Result};

const KEY_FORMAT: [u32; 8] = [7, 12, 15, 16, 17, 1, 2, 10]; // appearance scale idiom subtype identifier element part state

#[derive(Deserialize, Debug, Clone)]
pub struct Spec {
    /// "ios" (UIAppearance names) or "macosx" (NSAppearance names).
    #[serde(default = "default_platform")]
    pub platform: String,
    #[serde(default)]
    pub images: Vec<ImageSpec>,
    #[serde(default)]
    pub colors: Vec<ColorSpec>,
}
fn default_platform() -> String {
    "ios".into()
}

#[derive(Deserialize, Debug, Clone)]
pub struct ImageSpec {
    pub name: String,
    /// PNG path (relative to the spec file).
    pub file: String,
    #[serde(default = "one")]
    pub scale: u16,
    #[serde(default)]
    pub idiom: String,
    /// "any" (default), "light" or "dark".
    #[serde(default)]
    pub appearance: String,
    #[serde(default)]
    pub template: bool,
}
fn one() -> u16 {
    1
}

#[derive(Deserialize, Debug, Clone)]
pub struct ColorSpec {
    pub name: String,
    /// "srgb" (default), "p3", "gray", "extended-srgb".
    #[serde(default)]
    pub space: String,
    pub components: Vec<f64>,
    #[serde(default)]
    pub appearance: String,
    #[serde(default)]
    pub idiom: String,
}

fn idiom_value(s: &str) -> Result<u16> {
    Ok(match s {
        "" | "universal" => 0,
        "phone" | "iphone" => 1,
        "pad" | "ipad" => 2,
        "tv" => 3,
        "car" => 4,
        "watch" => 5,
        "mac" => 7,
        "vision" => 8,
        _ => return Err(err(format!("unknown idiom {s}"))),
    })
}

/// (appearance name, id) per platform, as Apple's catalogs number them.
fn appearance(platform: &str, a: &str) -> Result<(&'static str, u16)> {
    let ios = platform != "macosx";
    Ok(match (ios, a) {
        (true, "" | "any") => ("UIAppearanceAny", 0),
        (true, "dark") => ("UIAppearanceDark", 1),
        (true, "light") => ("UIAppearanceLight", 4),
        (false, "" | "any") => ("NSAppearanceNameSystem", 0),
        (false, "dark") => ("NSAppearanceNameDarkAqua", 1),
        (false, "light") => ("NSAppearanceNameAqua", 8),
        _ => return Err(err(format!("unknown appearance {a}"))),
    })
}

fn color_space(s: &str) -> Result<u32> {
    Ok(match s {
        "" | "srgb" => 1,
        "gray" | "gray-gamma-22" => 2,
        "p3" | "display-p3" => 3,
        "extended-srgb" => 4,
        "extended-linear-srgb" => 5,
        "extended-gray" => 6,
        _ => return Err(err(format!("unknown color space {s}"))),
    })
}

/// Any 16-bit identifier works as long as FACETKEYS, RENDITIONS and BITMAPKEYS
/// agree inside one file (CoreUI resolves name -> FACETKEYS -> identifier).
fn name_id(name: &str, used: &mut BTreeMap<u16, String>) -> u16 {
    let mut h: u32 = 0x811c9dc5;
    for b in name.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    let mut id = ((h >> 16) ^ (h & 0xffff)) as u16;
    loop {
        if id != 0 && used.get(&id).is_none_or(|n| n == name) {
            used.insert(id, name.to_string());
            return id;
        }
        id = id.wrapping_add(1);
    }
}

fn put_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_fixed_str(v: &mut Vec<u8>, s: &str, len: usize) {
    let b = s.as_bytes();
    let n = b.len().min(len - 1);
    v.extend_from_slice(&b[..n]);
    v.resize(v.len() + (len - n), 0);
}
fn tlv(out: &mut Vec<u8>, ty: u32, words: &[u32]) {
    put_u32(out, ty);
    put_u32(out, (words.len() * 4) as u32);
    for w in words {
        put_u32(out, *w);
    }
}

#[allow(clippy::too_many_arguments)]
fn csi(flags: u32, w: u32, h: u32, scale_x100: u32, pf: &[u8; 4], cs: u32, layout: u16, name: &str, tlvs: &[u8], body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"ISTC");
    put_u32(&mut v, 1);
    put_u32(&mut v, flags);
    put_u32(&mut v, w);
    put_u32(&mut v, h);
    put_u32(&mut v, scale_x100);
    v.extend_from_slice(pf);
    put_u32(&mut v, cs);
    put_u32(&mut v, 0);
    put_u16(&mut v, layout);
    put_u16(&mut v, 0);
    put_fixed_str(&mut v, name, 128);
    put_u32(&mut v, tlvs.len() as u32);
    put_u32(&mut v, 1);
    put_u32(&mut v, 0);
    put_u32(&mut v, body.len() as u32);
    v.extend_from_slice(tlvs);
    v.extend_from_slice(body);
    v
}

fn image_csi(name: &str, img: &codec::Image, scale: u16, template: bool) -> Result<Vec<u8>> {
    let (w, h) = (img.width, img.height);
    let bpr = (w * 4).div_ceil(32) * 32;
    let mut px = vec![0u8; bpr * h];
    let mut opaque = true;
    for y in 0..h {
        for x in 0..w {
            let s = &img.rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
            let a = s[3] as u32;
            opaque &= a == 255;
            let pm = |c: u8| ((c as u32 * a + 127) / 255) as u8;
            let d = y * bpr + x * 4;
            px[d..d + 4].copy_from_slice(&[pm(s[2]), pm(s[1]), pm(s[0]), s[3]]);
        }
    }
    // MLEC: alpha word (1 = has alpha, 2 = opaque, per the assetutil "Opaque"
    // join), compression 4 (lzfse), KCBC chunks of h/3 rows.
    let per = if h >= 3 { h / 3 } else { h.max(1) };
    let mut chunks = Vec::new();
    let mut y = 0;
    while y < h {
        let rows = per.min(h - y);
        let mut enc = Vec::new();
        lzfse_rust::encode_bytes(&px[y * bpr..(y + rows) * bpr], &mut enc).map_err(|e| err(format!("lzfse: {e}")))?;
        chunks.push((rows, enc));
        y += rows;
    }
    let mut body = Vec::new();
    body.extend_from_slice(b"MLEC");
    put_u32(&mut body, if opaque { 2 } else { 1 });
    put_u32(&mut body, 4);
    put_u32(&mut body, chunks.len() as u32);
    for (rows, data) in chunks {
        body.extend_from_slice(b"KCBC");
        body.extend_from_slice(&[0u8; 8]);
        put_u32(&mut body, rows as u32);
        put_u32(&mut body, data.len() as u32);
        body.extend_from_slice(&data);
    }
    let (w32, h32) = (w as u32, h as u32);
    let mut t = Vec::new();
    tlv(&mut t, 1001, &[1, 0, 0, w32, h32]);
    tlv(&mut t, 1003, &[1, 0, 0, 0, 0, w32, h32]);
    tlv(&mut t, 1004, &[0, 1.0f32.to_bits()]);
    tlv(&mut t, 1006, &[1]);
    tlv(&mut t, 1007, &[bpr as u32]);
    let flags = if template { 1 << 3 } else { 2 << 3 };
    Ok(csi(flags, w32, h32, scale as u32 * 100, b"BGRA", 1, 12, name, &t, &body))
}

fn color_csi(name: &str, space: u32, comps: &[f64]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(b"RLOC");
    put_u32(&mut body, 1);
    put_u32(&mut body, space);
    put_u32(&mut body, comps.len() as u32);
    for c in comps {
        body.extend_from_slice(&c.to_le_bytes());
    }
    let mut t = Vec::new();
    tlv(&mut t, 1004, &[0, 0]);
    tlv(&mut t, 1006, &[1]);
    csi(0, 0, 0, 0, &[0; 4], 0, 1009, name, &t, &body)
}

struct Rend {
    key: Vec<u16>,
    csi: Vec<u8>,
}
impl Rend {
    fn key_bytes(&self) -> Vec<u8> {
        self.key.iter().flat_map(|t| t.to_le_bytes()).collect()
    }
}

/// Build a catalog. `base` resolves relative image paths.
pub fn build(spec: &Spec, base: &std::path::Path) -> Result<Vec<u8>> {
    let mut used = BTreeMap::new();
    let mut facets: BTreeMap<String, (u16, u16)> = BTreeMap::new(); // name -> (id, part)
    let mut apps: BTreeMap<&'static str, u16> = BTreeMap::new();
    let (any_name, _) = appearance(&spec.platform, "any")?;
    apps.insert(any_name, 0);
    let mut rends = Vec::new();
    for im in &spec.images {
        let id = name_id(&im.name, &mut used);
        facets.insert(im.name.clone(), (id, 181));
        let (an, av) = appearance(&spec.platform, &im.appearance)?;
        apps.insert(an, av);
        let path = base.join(&im.file);
        let bytes = std::fs::read(&path).map_err(|e| err(format!("{}: {e}", path.display())))?;
        let img = codec::decode_png(&bytes)?;
        let fname = std::path::Path::new(&im.file).file_name().unwrap().to_string_lossy().into_owned();
        rends.push(Rend {
            key: vec![av, im.scale, idiom_value(&im.idiom)?, 0, id, 85, 181, 0],
            csi: image_csi(&fname, &img, im.scale, im.template)?,
        });
    }
    for c in &spec.colors {
        let id = name_id(&c.name, &mut used);
        facets.insert(c.name.clone(), (id, 217));
        let (an, av) = appearance(&spec.platform, &c.appearance)?;
        apps.insert(an, av);
        rends.push(Rend {
            key: vec![av, 1, idiom_value(&c.idiom)?, 0, id, 85, 217, 0],
            csi: color_csi(&c.name, color_space(&c.space)?, &c.components),
        });
    }
    rends.sort_by_key(|r| r.key_bytes());
    if rends.windows(2).any(|w| w[0].key == w[1].key) {
        return Err(err("duplicate rendition key (same name/scale/idiom/appearance twice)"));
    }

    let mut bom = BomBuilder::default();
    let carheader = bom.alloc();
    // keys before values, as Apple allocates them
    let mut app_entries = Vec::new();
    let mut app_sorted: Vec<(&str, u16)> = apps.iter().map(|(k, v)| (*k, *v)).collect();
    app_sorted.sort();
    for (n, v) in &app_sorted {
        let k = bom.push(n.as_bytes().to_vec());
        let val = bom.push(v.to_le_bytes().to_vec());
        app_entries.push((val, k, n.as_bytes().to_vec()));
    }
    let mut facet_entries = Vec::new();
    for (n, (id, part)) in &facets {
        let mut v = Vec::new();
        put_u16(&mut v, 0);
        put_u16(&mut v, 0);
        put_u16(&mut v, 3);
        for (a, x) in [(1u16, 85u16), (2, *part), (17, *id)] {
            put_u16(&mut v, a);
            put_u16(&mut v, x);
        }
        let k = bom.push(n.as_bytes().to_vec());
        let val = bom.push(v);
        facet_entries.push((val, k, n.as_bytes().to_vec()));
    }
    let mut kf = Vec::new();
    kf.extend_from_slice(b"tmfk");
    put_u32(&mut kf, 0);
    put_u32(&mut kf, KEY_FORMAT.len() as u32);
    for a in KEY_FORMAT {
        put_u32(&mut kf, a);
    }
    let keyformat = bom.push(kf);
    let mut rend_entries = Vec::new();
    for r in &rends {
        let kb = r.key_bytes();
        let k = bom.push(kb.clone());
        let v = bom.push(r.csi.clone());
        rend_entries.push((v, k, kb));
    }
    let mut meta = Vec::new();
    meta.extend_from_slice(b"META");
    put_fixed_str(&mut meta, "", 252);
    let platform = if spec.platform == "macosx" { "macosx" } else { "ios" };
    for s in ["", platform, "car-extract (macbox) test catalog writer"] {
        put_u32(&mut meta, 0);
        put_fixed_str(&mut meta, s, 252);
    }
    put_u32(&mut meta, 0);
    let extmeta = bom.push(meta);
    let rend_tree = bom.tree(&rend_entries)?;
    let facet_tree = bom.tree(&facet_entries)?;
    let app_tree = bom.tree(&app_entries)?;
    // BITMAPKEYS: per identifier, per KEYFORMAT attribute, mask of values used.
    let mut ids: Vec<u16> = facets.values().map(|(i, _)| *i).collect();
    ids.sort_unstable();
    let mut bmk = Vec::new();
    for id in ids {
        let mine: Vec<&Rend> = rends.iter().filter(|r| r.key[4] == id).collect();
        let masks: Vec<u32> = KEY_FORMAT
            .iter()
            .enumerate()
            .map(|(i, a)| match a {
                17 | 1 | 2 => u32::MAX,
                _ => mine.iter().fold(0, |m, r| m | 1u32.checked_shl(r.key[i] as u32).unwrap_or(0)),
            })
            .collect();
        let mut v = Vec::new();
        put_u32(&mut v, 1);
        put_u32(&mut v, 0);
        put_u32(&mut v, ((masks.len() + 1) * 4) as u32);
        put_u32(&mut v, masks.len() as u32);
        for m in masks {
            put_u32(&mut v, m);
        }
        let vb = bom.push(v);
        bmk.push((vb, id as u32));
    }
    let bmk_tree = bom.inline_tree(&bmk);

    let mut h = Vec::new();
    h.extend_from_slice(b"RATC");
    put_u32(&mut h, 975);
    put_u32(&mut h, 17);
    put_u32(&mut h, 0);
    put_u32(&mut h, rends.len() as u32);
    put_fixed_str(&mut h, "car-extract (macbox) test catalog", 128);
    put_fixed_str(&mut h, "car-extract (macbox)", 256);
    h.extend_from_slice(&[0u8; 16]);
    put_u32(&mut h, 0);
    put_u32(&mut h, 2);
    put_u32(&mut h, 1);
    put_u32(&mut h, 2);
    bom.set(carheader, h);

    Ok(bom.finish(&[
        ("CARHEADER", carheader),
        ("RENDITIONS", rend_tree),
        ("FACETKEYS", facet_tree),
        ("APPEARANCEKEYS", app_tree),
        ("KEYFORMAT", keyformat),
        ("EXTENDED_METADATA", extmeta),
        ("BITMAPKEYS", bmk_tree),
    ]))
}
