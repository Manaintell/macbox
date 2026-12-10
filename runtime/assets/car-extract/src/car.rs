//! Assets.car reader: CARHEADER, EXTENDED_METADATA, KEYFORMAT, APPEARANCEKEYS,
//! FACETKEYS, RENDITIONS (every rendition, any tree depth), CSI headers, TLVs
//! and body classification. Field layouts: docs/research/publish-car-format.md
//! §3 (this repository) and carfile-go `docs/assets-car-format.md` (MIT).

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use crate::bom::{cstr, le16, le32, Bom};
use crate::{err, Result};

/// Rendition attribute IDs (KEYFORMAT tokens). Names follow assetutil's
/// "Key Format" strings (kCRTheme<Name>Name).
pub fn attr_name(id: u32) -> String {
    match id {
        0 => "Look",
        1 => "Element",
        2 => "Part",
        3 => "Size",
        4 => "Direction",
        5 => "Placeholder",
        6 => "Value",
        7 => "Appearance",
        8 => "Dimension1",
        9 => "Dimension2",
        10 => "State",
        11 => "Layer",
        12 => "Scale",
        13 => "Localization",
        14 => "PresentationState",
        15 => "Idiom",
        16 => "Subtype",
        17 => "Identifier",
        18 => "PreviousValue",
        19 => "PreviousState",
        20 => "SizeClassHorizontal",
        21 => "SizeClassVertical",
        22 => "MemoryClass",
        23 => "GraphicsClass",
        24 => "DisplayGamut",
        25 => "DeploymentTarget",
        26 => "GlyphWeight",
        27 => "GlyphSize",
        _ => return format!("Attr{id}"),
    }
    .to_string()
}

pub mod attr {
    pub const ELEMENT: u32 = 1;
    pub const PART: u32 = 2;
    pub const DIRECTION: u32 = 4;
    pub const APPEARANCE: u32 = 7;
    pub const DIMENSION1: u32 = 8;
    pub const DIMENSION2: u32 = 9;
    pub const STATE: u32 = 10;
    pub const SCALE: u32 = 12;
    pub const LOCALIZATION: u32 = 13;
    pub const PRESENTATION_STATE: u32 = 14;
    pub const IDIOM: u32 = 15;
    pub const SUBTYPE: u32 = 16;
    pub const IDENTIFIER: u32 = 17;
    pub const PREVIOUS_VALUE: u32 = 18;
    pub const PREVIOUS_STATE: u32 = 19;
    pub const SIZE_CLASS_H: u32 = 20;
    pub const SIZE_CLASS_V: u32 = 21;
    pub const MEMORY_CLASS: u32 = 22;
    pub const GRAPHICS_CLASS: u32 = 23;
    pub const DISPLAY_GAMUT: u32 = 24;
    pub const DEPLOYMENT_TARGET: u32 = 25;
    pub const GLYPH_WEIGHT: u32 = 26;
    pub const GLYPH_SIZE: u32 = 27;
}

pub fn idiom_name(v: u16) -> &'static str {
    match v {
        0 => "universal",
        1 => "phone",
        2 => "pad",
        3 => "tv",
        4 => "car",
        5 => "watch",
        6 => "marketing",
        7 => "mac",
        8 => "vision",
        _ => "unknown",
    }
}

pub fn compression_name(c: u32) -> String {
    const N: [&str; 13] = [
        "uncompressed", "rle", "zip", "lzvn", "lzfse", "jpeg-lzfse", "blurred", "astc",
        "palette-img", "hevc", "deepmap-lzfse", "deepmap2", "dxtc",
    ];
    N.get(c as usize).map(|s| s.to_string()).unwrap_or_else(|| format!("compression{c}"))
}

#[derive(Debug, Clone, Default)]
pub struct Header {
    pub coreui_version: u32,
    pub storage_version: u32,
    pub timestamp: u32,
    pub rendition_count: u32,
    pub main_version: String,
    pub version_string: String,
    pub schema_version: u32,
    pub color_space_id: u32,
    pub key_semantics: u32,
    pub platform: String,
    pub platform_version: String,
    pub authoring_tool: String,
    pub thinning: String,
}

#[derive(Debug, Clone)]
pub enum Body {
    /// `MLEC` bitmap: compression code and the bytes after the 16-byte MLEC header.
    Bitmap { compression: u32, alpha_word: u32, data: Vec<u8> },
    /// `DWAR` raw data (original file bytes, possibly LZFSE-compressed).
    Raw { compressed: bool, data: Vec<u8> },
    /// `COLR` named colour.
    Color { color_space: u32, components: Vec<f64> },
    /// `SISM` multisize index: (width pt, height pt, index).
    Multisize(Vec<(u32, u32, u32)>),
    /// Anything else: tag and bytes.
    Other { tag: String, data: Vec<u8> },
    None,
}

#[derive(Debug, Clone)]
pub struct InternalLink {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub layout: u16,
    pub key: Vec<(u16, u16)>,
}

#[derive(Debug, Clone)]
pub struct Rendition {
    /// (attribute id, value) in KEYFORMAT order.
    pub key: Vec<(u32, u16)>,
    pub key_bytes: Vec<u8>,
    pub facet_name: Option<String>,
    pub csi_name: String,
    pub flags: u32,
    pub width: u32,
    pub height: u32,
    pub scale_x100: u32,
    /// As stored, e.g. `BGRA` (assetutil "ARGB"), ` 8AG`, `ATAD`.
    pub pixel_format: [u8; 4],
    pub color_space: u32,
    pub layout: u16,
    pub tlvs: Vec<(u32, Vec<u8>)>,
    pub body: Body,
    pub link: Option<InternalLink>,
    /// SHA-256 of the whole CSI value block (assetutil "SHA1Digest" candidate).
    pub sha256: String,
    pub size: usize,
}

impl Rendition {
    pub fn attr(&self, id: u32) -> Option<u16> {
        self.key.iter().find(|(a, _)| *a == id).map(|(_, v)| *v)
    }
    pub fn a(&self, id: u32) -> u16 {
        self.attr(id).unwrap_or(0)
    }
    /// Pixel format FourCC as assetutil/CoreUI names it (stored bytes reversed).
    pub fn pixel_format_name(&self) -> String {
        let mut p = self.pixel_format;
        p.reverse();
        String::from_utf8_lossy(&p).into_owned()
    }
    pub fn tlv(&self, ty: u32) -> Option<&[u8]> {
        self.tlvs.iter().find(|(t, _)| *t == ty).map(|(_, d)| d.as_slice())
    }
    /// CSI flags bits 4..7: "template rendering intent"? see is_template().
    pub fn compression(&self) -> Option<u32> {
        match &self.body {
            Body::Bitmap { compression, .. } => Some(*compression),
            _ => None,
        }
    }
}

pub struct Catalog {
    pub header: Header,
    pub key_format: Vec<u32>,
    /// appearance id -> name
    pub appearances: BTreeMap<u16, String>,
    /// identifier -> facet name (first one wins)
    pub facets: BTreeMap<u16, String>,
    /// all facets in tree order: (name, attributes)
    pub facet_list: Vec<(String, Vec<(u16, u16)>)>,
    pub renditions: Vec<Rendition>,
    pub vars: Vec<String>,
}

pub fn parse(bytes: &[u8]) -> Result<Catalog> {
    let bom = Bom::parse(bytes)?;
    let hdr = bom.var_block("CARHEADER")?;
    if hdr.len() < 436 || &hdr[..4] != b"RATC" {
        return Err(err("CARHEADER missing or not little-endian 'RATC'"));
    }
    let mut header = Header {
        coreui_version: le32(hdr, 4)?,
        storage_version: le32(hdr, 8)?,
        timestamp: le32(hdr, 12)?,
        rendition_count: le32(hdr, 16)?,
        main_version: cstr(&hdr[20..148]),
        version_string: cstr(&hdr[148..404]),
        schema_version: le32(hdr, 424)?,
        color_space_id: le32(hdr, 428)?,
        key_semantics: le32(hdr, 432)?,
        ..Default::default()
    };
    if let Ok(em) = bom.var_block("EXTENDED_METADATA") {
        if em.len() >= 1028 && &em[..4] == b"META" {
            header.thinning = cstr(&em[4..0x100]);
            header.platform_version = cstr(&em[0x104..0x200]);
            header.platform = cstr(&em[0x204..0x300]);
            header.authoring_tool = cstr(&em[0x304..0x400]);
        }
    }
    let kf = bom.var_block("KEYFORMAT")?;
    if kf.len() < 12 || &kf[..4] != b"tmfk" {
        return Err(err("KEYFORMAT missing"));
    }
    let n = le32(kf, 8)? as usize;
    let key_format: Vec<u32> = (0..n).map(|i| le32(kf, 12 + 4 * i)).collect::<Result<_>>()?;

    let mut appearances = BTreeMap::new();
    if bom.has_var("APPEARANCEKEYS") {
        for (k, v) in bom.tree("APPEARANCEKEYS")? {
            appearances.insert(le16(v, 0)?, String::from_utf8_lossy(k).into_owned());
        }
    }
    let mut facets = BTreeMap::new();
    let mut facet_list = Vec::new();
    for (k, v) in bom.tree("FACETKEYS")? {
        let name = String::from_utf8_lossy(k).into_owned();
        let cnt = le16(v, 4)? as usize;
        let attrs: Vec<(u16, u16)> = (0..cnt)
            .map(|i| Ok((le16(v, 6 + 4 * i)?, le16(v, 8 + 4 * i)?)))
            .collect::<Result<_>>()?;
        if let Some((_, id)) = attrs.iter().find(|(a, _)| *a as u32 == attr::IDENTIFIER) {
            facets.entry(*id).or_insert_with(|| name.clone());
        }
        facet_list.push((name, attrs));
    }
    let mut renditions = Vec::new();
    for (k, v) in bom.tree("RENDITIONS")? {
        if k.len() != key_format.len() * 2 {
            return Err(err("rendition key length does not match KEYFORMAT"));
        }
        let key: Vec<(u32, u16)> = key_format
            .iter()
            .enumerate()
            .map(|(i, a)| Ok((*a, le16(k, 2 * i)?)))
            .collect::<Result<_>>()?;
        let mut r = parse_csi(v, key)?;
        r.key_bytes = k.to_vec();
        r.facet_name = r.attr(attr::IDENTIFIER).and_then(|id| facets.get(&id).cloned());
        renditions.push(r);
    }
    Ok(Catalog {
        header,
        key_format,
        appearances,
        facets,
        facet_list,
        renditions,
        vars: bom.vars.iter().map(|(n, _)| n.clone()).collect(),
    })
}

pub fn parse_csi(b: &[u8], key: Vec<(u32, u16)>) -> Result<Rendition> {
    if b.len() < 184 || &b[..4] != b"ISTC" {
        return Err(err("rendition is not a CSI ('ISTC')"));
    }
    let tlv_len = le32(b, 168)? as usize;
    let bitmap_count = le32(b, 172)? as usize;
    // Bitmap-length list starts at 180 (count words); header is 180 + 4*count.
    let hdr_len = 180 + 4 * bitmap_count.max(1);
    let body_len = le32(b, 180)? as usize;
    let tlv_end = hdr_len
        .checked_add(tlv_len)
        .filter(|e| *e <= b.len())
        .ok_or_else(|| err("CSI TLV length out of range"))?;
    let mut tlvs = Vec::new();
    let mut p = hdr_len;
    while p + 8 <= tlv_end {
        let ty = le32(b, p)?;
        let l = le32(b, p + 4)? as usize;
        let end = (p + 8).checked_add(l).filter(|e| *e <= tlv_end);
        let Some(end) = end else { break };
        tlvs.push((ty, b[p + 8..end].to_vec()));
        p = end;
    }
    let body_end = tlv_end.saturating_add(body_len).min(b.len());
    let body = &b[tlv_end..body_end.max(tlv_end)];
    let parsed = parse_body(body)?;
    let mut pf = [0u8; 4];
    pf.copy_from_slice(&b[24..28]);
    let link = tlvs.iter().find(|(t, _)| *t == 1010).and_then(|(_, d)| parse_link(d).ok());
    let digest = Sha256::digest(b);
    Ok(Rendition {
        key,
        key_bytes: vec![],
        facet_name: None,
        csi_name: cstr(&b[40..168]),
        flags: le32(b, 8)?,
        width: le32(b, 12)?,
        height: le32(b, 16)?,
        scale_x100: le32(b, 20)?,
        pixel_format: pf,
        color_space: le32(b, 28)?,
        layout: le16(b, 36)?,
        tlvs,
        body: parsed,
        link,
        sha256: digest.iter().map(|x| format!("{x:02X}")).collect(),
        size: b.len(),
    })
}

fn parse_link(d: &[u8]) -> Result<InternalLink> {
    // 'INLK' u32 0 x y w h u16 layout u32 keyLen key...
    let x = le32(d, 8)?;
    let y = le32(d, 12)?;
    let w = le32(d, 16)?;
    let h = le32(d, 20)?;
    let layout = le16(d, 24)?;
    let kl = le32(d, 26)? as usize;
    let mut key = Vec::new();
    let mut p = 30;
    while p + 4 <= 30 + kl && p + 4 <= d.len() {
        key.push((le16(d, p)?, le16(d, p + 2)?));
        p += 4;
    }
    Ok(InternalLink { x, y, w, h, layout, key })
}

fn parse_body(body: &[u8]) -> Result<Body> {
    if body.len() < 4 {
        return Ok(Body::None);
    }
    let tag = &body[..4];
    Ok(match tag {
        b"MLEC" if body.len() >= 16 => Body::Bitmap {
            alpha_word: le32(body, 4)?,
            compression: le32(body, 8)?,
            data: body[16..].to_vec(),
        },
        b"DWAR" if body.len() >= 12 => {
            let l = le32(body, 8)? as usize;
            let data = body.get(12..12 + l).unwrap_or(&body[12..]).to_vec();
            let compressed = data.len() >= 4 && (&data[..4] == b"bvx2" || &data[..4] == b"bvxn" || &data[..4] == b"bvx-");
            Body::Raw { compressed, data }
        }
        b"RLOC" | b"COLR" if body.len() >= 16 => {
            let n = le32(body, 12)? as usize;
            let mut comps = Vec::new();
            for i in 0..n {
                let o = 16 + 8 * i;
                let v = body.get(o..o + 8).ok_or_else(|| err("COLR truncated"))?;
                comps.push(f64::from_le_bytes(v.try_into().unwrap()));
            }
            Body::Color { color_space: le32(body, 8)?, components: comps }
        }
        b"SISM" if body.len() >= 12 => {
            let n = le32(body, 8)? as usize;
            let list = (0..n)
                .map(|i| Ok((le32(body, 12 + 12 * i)?, le32(body, 16 + 12 * i)?, le32(body, 20 + 12 * i)?)))
                .collect::<Result<_>>()?;
            Body::Multisize(list)
        }
        _ => Body::Other { tag: String::from_utf8_lossy(tag).into_owned(), data: body.to_vec() },
    })
}
