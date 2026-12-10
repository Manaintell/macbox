//! Bitmap decoding: MLEC compression x CSI pixel format -> straight-alpha RGBA8.

pub mod deepmap2;
pub mod lzvn;

use std::io::Read;

use crate::bom::le32;
use crate::car::{Body, Rendition};
use crate::{err, Result};

#[derive(Debug, Clone)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    /// Straight (un-premultiplied) RGBA, 8 bits per channel.
    pub rgba: Vec<u8>,
    /// Source was a gray format (PNG can be written as gray+alpha).
    pub gray: bool,
}

/// Bytes per stored pixel for a CSI pixel format (stored FourCC bytes).
fn storage_bpp(pf: &[u8; 4]) -> Result<usize> {
    Ok(match pf {
        b"BGRA" => 4,
        b" 8AG" => 2,
        b"WBGR" => 8,
        b"61AG" => 4,
        b"8YAG" | b" 8 G" | b"8  G" => 1,
        _ => return Err(err(format!("unsupported pixel format {:?}", String::from_utf8_lossy(pf)))),
    })
}

fn lzfse(src: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    lzfse_rust::decode_bytes(src, &mut out).map_err(|e| err(format!("lzfse: {e}")))?;
    Ok(out)
}

fn gunzip(src: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(src)
        .read_to_end(&mut out)
        .or_else(|_| {
            out.clear();
            flate2::read::ZlibDecoder::new(src).read_to_end(&mut out)
        })
        .map_err(|e| err(format!("zip: {e}")))?;
    Ok(out)
}

/// KCBC chunk sequence: `'KCBC', 8 bytes, u32 rows, u32 len, payload`.
fn kcbc(src: &[u8], width: usize, height: usize, bpp: usize, f: &dyn Fn(&[u8]) -> Result<Vec<u8>>) -> Result<Vec<u8>> {
    let tight = width * bpp;
    let mut out = Vec::with_capacity(tight * height);
    let mut off = 0;
    let mut rows_done = 0;
    while off < src.len() && rows_done < height {
        if src.get(off..off + 4) != Some(b"KCBC".as_slice()) {
            return Err(err("KCBC: bad magic"));
        }
        let rows = le32(src, off + 12)? as usize;
        let len = le32(src, off + 16)? as usize;
        let d = f(src.get(off + 20..off + 20 + len).ok_or_else(|| err("KCBC: truncated"))?)?;
        if rows == 0 || d.len() % rows != 0 || d.len() / rows < tight {
            return Err(err("KCBC: chunk size"));
        }
        let srow = d.len() / rows;
        for r in 0..rows {
            out.extend_from_slice(&d[r * srow..r * srow + tight]);
        }
        rows_done += rows;
        off += 20 + len;
    }
    if rows_done != height {
        return Err(err("KCBC: rows do not add up"));
    }
    Ok(out)
}

/// CoreUI row RLE (MLEC compression 1). Ported from carfile-go `codec/rle/rle.go`
/// @ fd018181 (MIT; see ../../THIRD_PARTY.md): `u32 encoding, u32 w, u32 h,
/// h x u32 row offsets`, rows of packets `u32 (type << 24 | count)`, type 0x80 =
/// repeat one pixel, 0 = `count` literal pixels.
fn rle(src: &[u8], w: usize, h: usize, bpp: usize) -> Result<Vec<u8>> {
    let hdr = 12 + 4 * h;
    if src.len() < hdr || le32(src, 4)? as usize != w || le32(src, 8)? as usize != h {
        return Err(err("rle: bad header"));
    }
    let mut px = vec![0u8; w * h * bpp];
    for row in 0..h {
        let start = le32(src, 12 + 4 * row)? as usize;
        let end = if row + 1 < h { le32(src, 16 + 4 * row)? as usize } else { src.len() };
        if start < hdr || end < start || end > src.len() {
            return Err(err("rle: bad row range"));
        }
        let (mut p, mut x) = (start, 0usize);
        while p < end {
            let c = le32(src, p)?;
            p += 4;
            let n = (c & 0x00ff_ffff) as usize;
            if n == 0 || x + n > w {
                return Err(err("rle: packet overflows row"));
            }
            let d = (row * w + x) * bpp;
            match c >> 24 {
                0x80 => {
                    let pix = src.get(p..p + bpp).ok_or_else(|| err("rle: truncated"))?.to_vec();
                    p += bpp;
                    for i in 0..n {
                        px[d + i * bpp..d + (i + 1) * bpp].copy_from_slice(&pix);
                    }
                }
                0 => {
                    let lit = src.get(p..p + n * bpp).ok_or_else(|| err("rle: truncated"))?;
                    px[d..d + n * bpp].copy_from_slice(lit);
                    p += n * bpp;
                }
                t => return Err(err(format!("rle: packet type {t:#x}"))),
            }
            x += n;
        }
    }
    Ok(px)
}

fn strip_rows(px: Vec<u8>, width: usize, height: usize, bpp: usize) -> Result<Vec<u8>> {
    let tight = width * bpp;
    if px.len() == tight * height {
        return Ok(px);
    }
    if height == 0 || px.len() % height != 0 || px.len() / height < tight {
        return Err(err(format!("bitmap {} bytes for {width}x{height}x{bpp}", px.len())));
    }
    let srow = px.len() / height;
    Ok((0..height).flat_map(|r| px[r * srow..r * srow + tight].to_vec()).collect())
}

/// Decode the MLEC bitmap of a rendition into tight pixels in storage order.
/// Returns (pixels, bytes per pixel).
pub fn decode_storage(r: &Rendition) -> Result<(Vec<u8>, usize)> {
    let Body::Bitmap { compression, data, .. } = &r.body else {
        return Err(err("rendition has no MLEC bitmap"));
    };
    let (w, h) = (r.width as usize, r.height as usize);
    let bpp = storage_bpp(&r.pixel_format)?;
    let px = match compression {
        0 => strip_rows(data.clone(), w, h, bpp)?,
        1 => rle(data, w, h, bpp)?,
        2 => {
            if data.starts_with(b"KCBC") {
                kcbc(data, w, h, bpp, &gunzip)?
            } else {
                strip_rows(gunzip(data)?, w, h, bpp)?
            }
        }
        3 => strip_rows(lzvn::decode_up_to(data, w * h * bpp * 2 + 64)?, w, h, bpp)?,
        4 => {
            if data.starts_with(b"KCBC") {
                kcbc(data, w, h, bpp, &lzfse)?
            } else {
                strip_rows(lzfse(data)?, w, h, bpp)?
            }
        }
        11 => {
            let bm = deepmap2::decode(data)?;
            if bm.width != w || bm.height != h {
                return Err(err(format!("dmp2 {}x{} vs CSI {w}x{h}", bm.width, bm.height)));
            }
            let dbpp = bm.components * bm.bytes_per_component;
            if dbpp != bpp {
                // e.g. dmp2 format 1 (gray, no alpha) inside a GA8 CSI.
                return Ok((expand(&bm.pixels, dbpp, bpp), bpp));
            }
            bm.pixels
        }
        c => return Err(err(format!("unsupported compression {}", crate::car::compression_name(*c)))),
    };
    Ok((px, bpp))
}

fn expand(px: &[u8], from: usize, to: usize) -> Vec<u8> {
    // 1 -> 2 (gray -> gray+opaque alpha); 3 -> 4 (BGR -> BGRA opaque)
    let n = px.len() / from;
    let mut out = Vec::with_capacity(n * to);
    for i in 0..n {
        out.extend_from_slice(&px[i * from..i * from + from]);
        for _ in from..to {
            out.push(255);
        }
    }
    out
}

fn unpremul(c: u8, a: u8) -> u8 {
    if a == 0 || a == 255 {
        return if a == 0 { 0 } else { c };
    }
    ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8
}

/// Decode to straight RGBA8. CoreUI stores premultiplied alpha.
pub fn decode_rgba(r: &Rendition) -> Result<Image> {
    let (px, bpp) = decode_storage(r)?;
    let (w, h) = (r.width as usize, r.height as usize);
    let mut rgba = Vec::with_capacity(w * h * 4);
    let gray = bpp == 2 || bpp == 1 || &r.pixel_format == b"61AG";
    match &r.pixel_format {
        b"BGRA" => {
            for p in px.chunks_exact(4) {
                let a = p[3];
                rgba.extend_from_slice(&[unpremul(p[2], a), unpremul(p[1], a), unpremul(p[0], a), a]);
            }
        }
        b" 8AG" => {
            for p in px.chunks_exact(2) {
                let g = unpremul(p[0], p[1]);
                rgba.extend_from_slice(&[g, g, g, p[1]]);
            }
        }
        b"61AG" => {
            for p in px.chunks_exact(4) {
                let g16 = u16::from_le_bytes([p[0], p[1]]);
                let a16 = u16::from_le_bytes([p[2], p[3]]);
                let (g, a) = ((g16 >> 8) as u8, (a16 >> 8) as u8);
                let g = unpremul(g, a);
                rgba.extend_from_slice(&[g, g, g, a]);
            }
        }
        b"WBGR" => {
            // RGBW: four little-endian 16-bit components, B G R A, 0..10000
            // after carfile-go; 8-bit output is lossy for extended range.
            let to8 = |v: u16| -> u8 { if v >= 10000 { 255 } else { ((v as u32 * 255 + 5000) / 10000) as u8 } };
            for p in px.chunks_exact(8) {
                let b = to8(u16::from_le_bytes([p[0], p[1]]));
                let g = to8(u16::from_le_bytes([p[2], p[3]]));
                let rr = to8(u16::from_le_bytes([p[4], p[5]]));
                let a = to8(u16::from_le_bytes([p[6], p[7]]));
                rgba.extend_from_slice(&[unpremul(rr, a), unpremul(g, a), unpremul(b, a), a]);
            }
        }
        _ => {
            for &g in &px {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
    }
    if rgba.len() != w * h * 4 {
        return Err(err("decoded size mismatch"));
    }
    Ok(Image { width: w, height: h, rgba, gray })
}

pub fn crop(img: &Image, x: usize, y_lower_left: usize, w: usize, h: usize) -> Result<Image> {
    // Internal-link crop rectangles use a lower-left origin.
    if x + w > img.width || y_lower_left + h > img.height {
        return Err(err("internal link crop out of range"));
    }
    let top = img.height - y_lower_left - h;
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in top..top + h {
        let s = (row * img.width + x) * 4;
        rgba.extend_from_slice(&img.rgba[s..s + w * 4]);
    }
    Ok(Image { width: w, height: h, rgba, gray: img.gray })
}

pub fn encode_png(img: &Image) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.width as u32, img.height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(|e| err(format!("png: {e}")))?;
        w.write_image_data(&img.rgba).map_err(|e| err(format!("png: {e}")))?;
    }
    Ok(out)
}

pub fn decode_png(bytes: &[u8]) -> Result<Image> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(|e| err(format!("png: {e}")))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or_else(|| err("png: size"))?];
    let info = reader.next_frame(&mut buf).map_err(|e| err(format!("png: {e}")))?;
    let (w, h) = (info.width as usize, info.height as usize);
    let src = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => src.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => src.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => src.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err(err("png: indexed not expanded")),
    };
    Ok(Image { width: w, height: h, rgba, gray: false })
}
