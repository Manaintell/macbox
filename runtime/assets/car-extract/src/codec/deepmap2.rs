//! CoreUI "deepmap2" (MLEC compression 11) bitmap decoder.
//!
//! Ported from carfile-go `codec/deepmap2/deepmap2.go` @ fd018181 (MIT,
//! Copyright (c) 2026 devcxm; see ../../THIRD_PARTY.md). This is not a
//! clean-room implementation: the layout below (dmp2 header, methods
//! raw/default/lossless/palette, the per-row predictor and the YCoCg-R style
//! colour transform) comes from that project. The output channel order was
//! checked independently against pixels that macOS's own AppKit decodes from
//! the same catalogs (runtime/assets/README.md, "Pixel oracle").
//!
//! Layout (all little-endian):
//! ```text
//! u32 version=1, u32 encoding, u64 length, then `length` bytes:
//!   'dmp2' u8 method u8 blobVersion=1 u8 ? u8 pixelFormat u16 width u16 height
//!   method 1 raw:      tight pixels
//!   method 2 default:  u32 len0, seg0, [u32 lenN, segN]...  (each seg LZFSE or raw LZVN)
//!                      seg = alpha plane | 1 predictor byte per row | hi plane | lo plane
//!   method 3 lossless: same segment framing, segments are tight pixels
//!   method 4 palette:  u32 (count | comps<<16), palette, u32 len, LZFSE/LZVN(planes + indices)
//! ```
//! A deepmap2 body can also be a sequence of `KCBC` chunks, each holding one
//! of the above for a horizontal band.

use super::lzvn;
use crate::bom::{le16, le32, le64};
use crate::{err, Result};

#[derive(Debug, Clone)]
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub pixel_format: u8,
    pub components: usize,
    pub bytes_per_component: usize,
    pub method: u8,
    /// Tight pixels, `components × bytes_per_component` per pixel.
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Layout {
    comps: usize,
    bpc: usize,
    alpha: bool,
}
impl Layout {
    fn bpp(&self) -> usize {
        self.comps * self.bpc
    }
}

fn layout(fmt: u8) -> Result<Layout> {
    Ok(match fmt {
        1 => Layout { comps: 1, bpc: 1, alpha: false },
        2 => Layout { comps: 2, bpc: 1, alpha: true },
        3 => Layout { comps: 3, bpc: 1, alpha: false },
        4 => Layout { comps: 4, bpc: 1, alpha: true },
        20 => Layout { comps: 4, bpc: 2, alpha: true },
        _ => return Err(err(format!("dmp2: unsupported pixel format {fmt}"))),
    })
}

fn is_lzfse(b: &[u8]) -> bool {
    b.len() >= 4 && (&b[..4] == b"bvx2" || &b[..4] == b"bvx-" || &b[..4] == b"bvxn" || &b[..4] == b"bvx1")
}

fn segment(src: &[u8], expected: usize) -> Result<Vec<u8>> {
    if is_lzfse(src) {
        let mut out = Vec::with_capacity(expected);
        lzfse_rust::decode_bytes(src, &mut out).map_err(|e| err(format!("dmp2 lzfse: {e}")))?;
        Ok(out)
    } else {
        lzvn::decode_up_to(src, expected.max(16))
    }
}

pub fn decode(src: &[u8]) -> Result<Bitmap> {
    if src.len() >= 4 && &src[..4] == b"KCBC" {
        return decode_kcbc(src);
    }
    if src.len() < 28 {
        return Err(err("dmp2: truncated"));
    }
    if le32(src, 0)? != 1 {
        return Err(err(format!("dmp2: container version {}", le32(src, 0)?)));
    }
    let outer_len = le64(src, 8)? as usize;
    let end = 16usize
        .checked_add(outer_len)
        .filter(|e| *e <= src.len())
        .ok_or_else(|| err("dmp2: container length"))?;
    if &src[16..20] != b"dmp2" {
        return Err(err("dmp2: bad magic"));
    }
    let method = src[20];
    if src[21] != 1 {
        return Err(err(format!("dmp2: blob version {}", src[21])));
    }
    let pf = src[23];
    let l = layout(pf)?;
    let width = le16(src, 24)? as usize;
    let height = le16(src, 26)? as usize;
    if width == 0 || height == 0 {
        return Err(err("dmp2: zero geometry"));
    }
    let pixel_bytes = width * height * l.bpp();
    let mut bm = Bitmap {
        width,
        height,
        pixel_format: pf,
        components: l.comps,
        bytes_per_component: l.bpc,
        method,
        pixels: vec![],
    };
    if method == 1 {
        let p = &src[28..end];
        if p.len() != pixel_bytes {
            return Err(err("dmp2 raw: size mismatch"));
        }
        bm.pixels = p.to_vec();
        return Ok(bm);
    }
    if end < 32 {
        return Err(err("dmp2: descriptor truncated"));
    }
    let desc = le32(src, 28)?;
    let payload = &src[32..end];
    match method {
        2 => {
            let (px, rows) = default_segments(payload, desc, width, l, height)?;
            bm.pixels = px;
            bm.height = rows;
        }
        3 => {
            let px = segments(payload, desc, pixel_bytes)?;
            let row = width * l.bpp();
            if px.len() % row != 0 || px.is_empty() {
                return Err(err("dmp2 lossless: partial row"));
            }
            bm.height = px.len() / row;
            bm.pixels = px;
        }
        4 => {
            let count = (desc & 0xffff) as usize;
            let pcomps = (desc >> 16) as usize;
            if count == 0 || count > 256 || pcomps == 0 || pcomps > l.comps {
                return Err(err("dmp2 palette: bad descriptor"));
            }
            let stride = l.bpp();
            let pal_bytes = count * stride;
            let enc_len = le32(payload, pal_bytes)? as usize;
            let enc = payload
                .get(pal_bytes + 4..pal_bytes + 4 + enc_len)
                .ok_or_else(|| err("dmp2 palette: index stream truncated"))?;
            let n = width * height;
            let sep = l.comps - pcomps;
            let plane_bytes = n * sep * l.bpc;
            let decoded = segment(enc, plane_bytes + n)?;
            if decoded.len() != plane_bytes + n {
                return Err(err("dmp2 palette: decoded size mismatch"));
            }
            let pal = &payload[..pal_bytes];
            let idx = &decoded[plane_bytes..];
            let mut px = vec![0u8; n * stride];
            for (i, &ix) in idx.iter().enumerate() {
                let ix = ix as usize;
                if ix >= count {
                    return Err(err("dmp2 palette: index out of range"));
                }
                px[i * stride..(i + 1) * stride].copy_from_slice(&pal[ix * stride..(ix + 1) * stride]);
                for c in 0..sep {
                    let s = c * n * l.bpc + i * l.bpc;
                    let d = i * stride + (pcomps + c) * l.bpc;
                    px[d..d + l.bpc].copy_from_slice(&decoded[s..s + l.bpc]);
                }
            }
            bm.pixels = px;
        }
        m => return Err(err(format!("dmp2: unsupported method {m}"))),
    }
    Ok(bm)
}

fn segments(src: &[u8], first: u32, expected: usize) -> Result<Vec<u8>> {
    let mut rem = src;
    let mut len = first as usize;
    let mut all = Vec::new();
    loop {
        if len == 0 || len > rem.len() {
            return Err(err("dmp2: segment length"));
        }
        let d = segment(&rem[..len], expected.saturating_sub(all.len()))?;
        all.extend_from_slice(&d);
        rem = &rem[len..];
        if rem.is_empty() {
            return Ok(all);
        }
        len = le32(rem, 0)? as usize;
        rem = &rem[4..];
    }
}

fn default_segments(src: &[u8], first: u32, width: usize, l: Layout, first_h: usize) -> Result<(Vec<u8>, usize)> {
    let mut rem = src;
    let mut len = first as usize;
    let mut px = Vec::new();
    let mut rows_total = 0;
    let (res, alpha_row) = if l.alpha { (l.comps - 1, width) } else { (l.comps, 0) };
    let row_bytes = alpha_row + 1 + 2 * res * width;
    loop {
        if len == 0 || len > rem.len() {
            return Err(err("dmp2 default: segment length"));
        }
        let expected = (first_h * row_bytes + 15) & !15;
        let d = segment(&rem[..len], expected)?;
        let rows = d.len() / row_bytes;
        if rows == 0 || d.len() - rows * row_bytes >= 16 {
            return Err(err("dmp2 default: cannot derive rows"));
        }
        px.extend_from_slice(&default_pixels(&d, width, rows, l)?);
        rows_total += rows;
        rem = &rem[len..];
        if rem.is_empty() {
            return Ok((px, rows_total));
        }
        len = le32(rem, 0)? as usize;
        rem = &rem[4..];
    }
}

/// Reconstruct pixels of one default-method band.
fn default_pixels(src: &[u8], width: usize, height: usize, l: Layout) -> Result<Vec<u8>> {
    let n = width * height;
    let (res, alpha_bytes) = if l.alpha { (l.comps - 1, n) } else { (l.comps, 0) };
    let needed = alpha_bytes + height + 2 * res * n;
    if src.len() < needed {
        return Err(err("dmp2 default: short band"));
    }
    let alpha = &src[..alpha_bytes];
    let pred = &src[alpha_bytes..alpha_bytes + height];
    let hi = &src[alpha_bytes + height..alpha_bytes + height + res * n];
    let lo = &src[alpha_bytes + height + res * n..needed];
    let mut prev = vec![0i16; width * 3];
    let mut cur = vec![0i16; width * 3];
    let mut out = vec![0u8; n * l.bpp()];
    for row in 0..height {
        cur.iter_mut().for_each(|v| *v = 0);
        for col in 0..width {
            for c in 0..res {
                let i = (row * width + col) * res + c;
                let e = (lo[i] as u16) | ((hi[i] as u16) << 8);
                let mut v = (e >> 1) as i16;
                if e & 1 != 0 {
                    v = v.wrapping_neg();
                }
                cur[col * 3 + c] = v;
            }
        }
        unpredict(&mut cur, &prev, pred[row]);
        for col in 0..width {
            let s = col * 3;
            let d = (row * width + col) * l.bpp();
            if res == 1 {
                out[d] = cur[s] as u8;
                if l.alpha {
                    out[d + 1] = alpha[row * width + col];
                }
                continue;
            }
            let y = cur[s] as i32;
            let co = ((cur[s + 1] as u16) << 1) as i16 as i32;
            let cg = ((cur[s + 2] as u16) << 1) as i16 as i32;
            let t = (y - cg / 2) as i16 as i32;
            let g = (t + cg) as i16;
            let b = (t - co / 2) as i16;
            let r = (b as i32 + co) as i16;
            // Byte order: carfile-go names these "red, green, blue" but treats
            // the result as stored BGRA; verified against the AppKit oracle.
            if l.bpc == 1 {
                out[d] = r as u8;
                out[d + 1] = g as u8;
                out[d + 2] = b as u8;
                if l.alpha {
                    out[d + 3] = alpha[row * width + col];
                }
            } else {
                let w = |v: i16| -> u16 {
                    if v < 0 {
                        0
                    } else if v >= 512 {
                        10000
                    } else {
                        ((v as u32 * 10000 + 256) / 512) as u16
                    }
                };
                out[d..d + 2].copy_from_slice(&w(b).to_le_bytes());
                out[d + 2..d + 4].copy_from_slice(&w(g).to_le_bytes());
                out[d + 4..d + 6].copy_from_slice(&w(r).to_le_bytes());
                let a = (alpha[row * width + col] as u32 * 10000 + 127) / 255;
                out[d + 6..d + 8].copy_from_slice(&(a as u16).to_le_bytes());
            }
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    Ok(out)
}

fn unpredict(row: &mut [i16], prev: &[i16], p: u8) {
    let add = |a: i16, b: i16| a.wrapping_add(b);
    match p {
        1 => {
            for c in 0..3 {
                row[c] = add(row[c], prev[c]);
            }
            let mut i = 3;
            while i < row.len() {
                let left = row[i - 3] as i32;
                let up = prev[i] as i32;
                let ul = prev[i - 3] as i32;
                let use_up = (up - ul).abs() > (left - ul).abs();
                for c in 0..3 {
                    let pv = if use_up { prev[i + c] } else { row[i - 3 + c] };
                    row[i + c] = add(row[i + c], pv);
                }
                i += 3;
            }
        }
        2 => {
            for i in 3..row.len() {
                row[i] = add(row[i], row[i - 3]);
            }
        }
        3 => {
            for i in 0..row.len() {
                row[i] = add(row[i], prev[i]);
            }
        }
        4 => {
            for c in 0..3 {
                row[c] = add(row[c], prev[c]);
            }
            for i in 3..row.len() {
                let mut s = row[i - 3] as i32 + prev[i] as i32 + 1;
                if s < 0 {
                    s += 1;
                }
                row[i] = add(row[i], (s >> 1) as i16);
            }
        }
        _ => {}
    }
}

fn decode_kcbc(src: &[u8]) -> Result<Bitmap> {
    let mut off = 0;
    let mut result: Option<Bitmap> = None;
    while off < src.len() {
        if src.get(off..off + 4) != Some(b"KCBC".as_slice()) {
            return Err(err("dmp2 KCBC: bad magic"));
        }
        let rows = le32(src, off + 12)? as usize;
        let len = le32(src, off + 16)? as usize;
        let payload = src.get(off + 20..off + 20 + len).ok_or_else(|| err("dmp2 KCBC: truncated"))?;
        let b = decode(payload)?;
        if b.height != rows {
            return Err(err("dmp2 KCBC: row mismatch"));
        }
        match result.as_mut() {
            None => result = Some(b),
            Some(r) => {
                if r.width != b.width || r.components != b.components {
                    return Err(err("dmp2 KCBC: geometry mismatch"));
                }
                r.pixels.extend_from_slice(&b.pixels);
                r.height += b.height;
            }
        }
        off += 20 + len;
    }
    result.ok_or_else(|| err("dmp2 KCBC: empty"))
}
