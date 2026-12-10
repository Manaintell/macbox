//! In-memory screen images: X `ZPixmap` -> RGB8 conversion, fast PNG encoding, PNG decoding
//! (to compare against ImageMagick output) and a changed-region diff for streaming.
//!
//! No I/O here; [`crate::xserver`] fetches the pixels.

use macbox_core::{Error, Result};

/// An RGB8 image, rows top to bottom, no padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// `width * height * 3` bytes.
    pub rgb: Vec<u8>,
}

/// A rectangle in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// How an X server lays out `ZPixmap` image data (from the connection setup and root visual).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelLayout {
    /// Bits per pixel of the image format for the drawable's depth (8, 16, 24 or 32).
    pub bits_per_pixel: u8,
    /// Scanline pad in bits (8, 16 or 32).
    pub scanline_pad: u8,
    /// Server image byte order is most-significant-byte first.
    pub msb_first: bool,
    pub red_mask: u32,
    pub green_mask: u32,
    pub blue_mask: u32,
}

impl PixelLayout {
    /// The usual 24-bit TrueColor layout of Xvfb on x86 (32 bpp, LSB first, 0xRRGGBB).
    pub const XRGB8888_LSB: PixelLayout = PixelLayout {
        bits_per_pixel: 32,
        scanline_pad: 32,
        msb_first: false,
        red_mask: 0x00ff_0000,
        green_mask: 0x0000_ff00,
        blue_mask: 0x0000_00ff,
    };

    /// Bytes per scanline of a `width`-pixel image.
    pub fn stride(&self, width: u32) -> usize {
        let bits = width as usize * self.bits_per_pixel as usize;
        let pad = self.scanline_pad.max(8) as usize;
        bits.div_ceil(pad) * pad / 8
    }
}

/// Extract the channel selected by `mask` from `pixel`, scaled to 0..=255.
fn channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    let v = (pixel & mask) >> shift;
    if max == 0xff {
        v as u8
    } else {
        // Round to nearest, as ImageMagick's ScaleAnyToQuantum does.
        ((u64::from(v) * 255 + u64::from(max) / 2) / u64::from(max)) as u8
    }
}

/// Convert `ZPixmap` data of a `width` x `height` image to RGB8.
pub fn zpixmap_to_rgb(data: &[u8], width: u32, height: u32, l: &PixelLayout) -> Result<Frame> {
    let stride = l.stride(width);
    let need = stride * height as usize;
    if data.len() < need {
        return Err(Error::protocol(format!(
            "X image too short: {} bytes for {width}x{height} (need {need})",
            data.len()
        )));
    }
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    // Fast path: the common XRGB8888 little-endian layout.
    if *l == PixelLayout::XRGB8888_LSB {
        for row in data[..need].chunks_exact(stride) {
            for px in row[..width as usize * 4].chunks_exact(4) {
                rgb.extend_from_slice(&[px[2], px[1], px[0]]);
            }
        }
    } else {
        let bpp = match l.bits_per_pixel {
            8 | 16 | 24 | 32 => l.bits_per_pixel as usize / 8,
            other => {
                return Err(Error::protocol(format!(
                    "unsupported X image format: {other} bits per pixel"
                )))
            }
        };
        for row in data[..need].chunks_exact(stride) {
            for px in row[..width as usize * bpp].chunks_exact(bpp) {
                let mut v: u32 = 0;
                if l.msb_first {
                    for b in px {
                        v = (v << 8) | u32::from(*b);
                    }
                } else {
                    for b in px.iter().rev() {
                        v = (v << 8) | u32::from(*b);
                    }
                }
                rgb.extend_from_slice(&[
                    channel(v, l.red_mask),
                    channel(v, l.green_mask),
                    channel(v, l.blue_mask),
                ]);
            }
        }
    }
    Ok(Frame { width, height, rgb })
}

impl Frame {
    /// Encode as an 8-bit RGB PNG with the fast (fdeflate) compressor.
    pub fn to_png(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.rgb.len() / 8 + 1024);
        {
            let mut enc = png::Encoder::new(&mut out, self.width, self.height);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            let mut w = enc
                .write_header()
                .map_err(|e| Error::protocol(format!("png encode: {e}")))?;
            w.write_image_data(&self.rgb)
                .map_err(|e| Error::protocol(format!("png encode: {e}")))?;
            w.finish()
                .map_err(|e| Error::protocol(format!("png encode: {e}")))?;
        }
        Ok(out)
    }

    /// The sub-image `r` (clipped to the frame).
    pub fn crop(&self, r: Rect) -> Frame {
        let x0 = r.x.min(self.width);
        let y0 = r.y.min(self.height);
        let x1 = r.x.saturating_add(r.width).min(self.width);
        let y1 = r.y.saturating_add(r.height).min(self.height);
        let (w, h) = (x1 - x0, y1 - y0);
        let mut rgb = Vec::with_capacity(w as usize * h as usize * 3);
        for y in y0..y1 {
            let start = (y as usize * self.width as usize + x0 as usize) * 3;
            rgb.extend_from_slice(&self.rgb[start..start + w as usize * 3]);
        }
        Frame {
            width: w,
            height: h,
            rgb,
        }
    }

    /// RGBA8 copy (alpha 255).
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.rgb.len() / 3 * 4);
        for p in self.rgb.chunks_exact(3) {
            v.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
        v
    }
}

/// Decode any PNG (gray, palette, 16-bit, with or without alpha) to `(width, height, RGBA8)`.
/// Used to compare screenshots from different encoders pixel by pixel.
pub fn decode_png_rgba(png: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let err = |e: png::DecodingError| Error::protocol(format!("png decode: {e}"));
    let mut dec = png::Decoder::new(std::io::Cursor::new(png));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(err)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| Error::protocol("png decode: image too large"))?;
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(err)?;
    buf.truncate(info.buffer_size());
    let n = info.width as usize * info.height as usize;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => {
            let mut v = Vec::with_capacity(n * 4);
            for p in buf.chunks_exact(3) {
                v.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
            v
        }
        png::ColorType::GrayscaleAlpha => {
            let mut v = Vec::with_capacity(n * 4);
            for p in buf.chunks_exact(2) {
                v.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
            v
        }
        png::ColorType::Grayscale => {
            let mut v = Vec::with_capacity(n * 4);
            for g in &buf {
                v.extend_from_slice(&[*g, *g, *g, 255]);
            }
            v
        }
        png::ColorType::Indexed => {
            return Err(Error::protocol("png decode: palette was not expanded"));
        }
    };
    Ok((info.width, info.height, rgba))
}

/// The smallest rectangle containing every pixel that differs between `a` and `b` (same size),
/// or `None` when they are identical. Errors if the sizes differ.
pub fn changed_region(a: &Frame, b: &Frame) -> Result<Option<Rect>> {
    if (a.width, a.height) != (b.width, b.height) || a.rgb.len() != b.rgb.len() {
        return Err(Error::Config(format!(
            "changed_region: frame sizes differ ({}x{} vs {}x{})",
            a.width, a.height, b.width, b.height
        )));
    }
    let row = a.width as usize * 3;
    if row == 0 {
        return Ok(None);
    }
    let rows_a = a.rgb.chunks_exact(row);
    let rows_b = b.rgb.chunks_exact(row);
    let (mut y0, mut y1) = (u32::MAX, 0u32);
    let (mut x0, mut x1) = (u32::MAX, 0u32);
    for (y, (ra, rb)) in rows_a.zip(rows_b).enumerate() {
        if ra == rb {
            continue;
        }
        let first = ra.iter().zip(rb).position(|(p, q)| p != q).unwrap_or(0) / 3;
        let last = row
            - 1
            - ra.iter()
                .rev()
                .zip(rb.iter().rev())
                .position(|(p, q)| p != q)
                .unwrap_or(0);
        let last = last / 3;
        y0 = y0.min(y as u32);
        y1 = y as u32;
        x0 = x0.min(first as u32);
        x1 = x1.max(last as u32);
    }
    if y0 == u32::MAX {
        return Ok(None);
    }
    Ok(Some(Rect {
        x: x0,
        y: y0,
        width: x1 - x0 + 1,
        height: y1 - y0 + 1,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> Frame {
        let mut rgb = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgb.extend_from_slice(&f(x, y));
            }
        }
        Frame {
            width: w,
            height: h,
            rgb,
        }
    }

    #[test]
    fn xrgb_lsb_with_row_padding_ignored() {
        // 2x2, 32 bpp: stride 8 bytes, BGRX in memory.
        let data = [
            0x03, 0x02, 0x01, 0x00, 0x06, 0x05, 0x04, 0xff, //
            0x09, 0x08, 0x07, 0x00, 0x0c, 0x0b, 0x0a, 0x00,
        ];
        let f = zpixmap_to_rgb(&data, 2, 2, &PixelLayout::XRGB8888_LSB).unwrap();
        assert_eq!(f.rgb, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert!(zpixmap_to_rgb(&data[..15], 2, 2, &PixelLayout::XRGB8888_LSB).is_err());
    }

    #[test]
    fn generic_layouts() {
        // Same image as above, but MSB-first (XRGB in memory) through the generic path.
        let l = PixelLayout {
            msb_first: true,
            ..PixelLayout::XRGB8888_LSB
        };
        let data = [0x00, 0x01, 0x02, 0x03];
        assert_eq!(zpixmap_to_rgb(&data, 1, 1, &l).unwrap().rgb, [1, 2, 3]);
        // RGB565, LSB first, 3 pixels in a 32-bit padded scanline (6 bytes + 2 pad).
        let l = PixelLayout {
            bits_per_pixel: 16,
            scanline_pad: 32,
            msb_first: false,
            red_mask: 0xf800,
            green_mask: 0x07e0,
            blue_mask: 0x001f,
        };
        assert_eq!(l.stride(3), 8);
        let px = |v: u16| v.to_le_bytes();
        let mut data = Vec::new();
        data.extend_from_slice(&px(0xffff));
        data.extend_from_slice(&px(0xf800));
        data.extend_from_slice(&px(0x0010)); // blue 16/31
        data.extend_from_slice(&[0xaa, 0xaa]);
        let f = zpixmap_to_rgb(&data, 3, 1, &l).unwrap();
        assert_eq!(f.rgb, [255, 255, 255, 255, 0, 0, 0, 0, 132]);
        // 24 bpp packed, odd width, 8-bit pad.
        let l = PixelLayout {
            bits_per_pixel: 24,
            scanline_pad: 8,
            ..PixelLayout::XRGB8888_LSB
        };
        assert_eq!(l.stride(3), 9);
        let f = zpixmap_to_rgb(&[3, 2, 1, 6, 5, 4, 9, 8, 7], 3, 1, &l).unwrap();
        assert_eq!(f.rgb, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let bad = PixelLayout {
            bits_per_pixel: 4,
            ..l
        };
        assert!(zpixmap_to_rgb(&[0; 16], 2, 2, &bad).is_err());
    }

    #[test]
    fn png_round_trip_is_lossless() {
        let f = frame(37, 23, |x, y| {
            [(x * 7) as u8, (y * 11) as u8, ((x ^ y) * 3) as u8]
        });
        let png = f.to_png().unwrap();
        assert_eq!(
            macbox_core::Screenshot::png_dimensions(&png),
            Some((37, 23))
        );
        let (w, h, rgba) = decode_png_rgba(&png).unwrap();
        assert_eq!((w, h), (37, 23));
        assert_eq!(rgba, f.to_rgba());
    }

    /// Real screenshots taken with ImageMagick `import` in E2B decode, and re-encoding them
    /// with our encoder keeps every pixel.
    #[test]
    fn imagemagick_fixtures_reencode_identically() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for name in ["darling-before-tap.png", "darling-after-tap.png"] {
            let png = std::fs::read(dir.join(name)).unwrap();
            let (w, h, rgba) = decode_png_rgba(&png).unwrap();
            let rgb: Vec<u8> = rgba
                .chunks_exact(4)
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect();
            let f = Frame {
                width: w,
                height: h,
                rgb,
            };
            let (w2, h2, rgba2) = decode_png_rgba(&f.to_png().unwrap()).unwrap();
            assert_eq!((w2, h2), (w, h));
            assert!(rgba2 == rgba, "{name}: pixels differ after re-encoding");
        }
    }

    #[test]
    fn crop_and_changed_region() {
        let a = frame(10, 8, |_, _| [0, 0, 0]);
        assert_eq!(changed_region(&a, &a).unwrap(), None);
        let b = frame(10, 8, |x, y| {
            if (3..=6).contains(&x) && (2..=4).contains(&y) && (x + y) % 2 == 0 {
                [1, 0, 0]
            } else {
                [0, 0, 0]
            }
        });
        let r = changed_region(&a, &b).unwrap().unwrap();
        assert_eq!(
            r,
            Rect {
                x: 3,
                y: 2,
                width: 4,
                height: 3
            }
        );
        // Only the last byte (blue) of the last pixel differs.
        let mut c = a.clone();
        *c.rgb.last_mut().unwrap() = 9;
        assert_eq!(
            changed_region(&a, &c).unwrap(),
            Some(Rect {
                x: 9,
                y: 7,
                width: 1,
                height: 1
            })
        );
        assert!(changed_region(&a, &frame(2, 2, |_, _| [0, 0, 0])).is_err());

        let cr = b.crop(r);
        assert_eq!((cr.width, cr.height), (4, 3));
        assert_eq!(&cr.rgb[..3], &[0, 0, 0]); // (3,2): 5 odd
        assert_eq!(&cr.rgb[3..6], &[1, 0, 0]); // (4,2)
        let clipped = b.crop(Rect {
            x: 8,
            y: 6,
            width: 100,
            height: 100,
        });
        assert_eq!((clipped.width, clipped.height), (2, 2));
    }
}
