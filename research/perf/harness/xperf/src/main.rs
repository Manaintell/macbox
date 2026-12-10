//! research/perf prototype (not shipped): how fast could capture and input be without spawning
//! `import` / `xdotool` per call? Uses one persistent X connection (x11rb) to $DISPLAY.
//!
//!   xperf capture <n> <out.json>            XGetImage(root) + PNG encode (fast / default), n runs
//!   xperf fb <xwd-file> <n> <out.json>      read an `Xvfb -fbdir` framebuffer file + PNG encode
//!   xperf tap <n> <x> <y> <app.log> <out.json>   XTest click + time until the app logs a click
//!   xperf type <n> <text> <out.json>        XTest key press/release per char, no delay
//!
//! All times are milliseconds from a monotonic clock inside this process.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
use x11rb::protocol::xtest::ConnectionExt as _;

type R<T> = Result<T, Box<dyn std::error::Error>>;
type Samples = BTreeMap<String, Vec<f64>>;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// BGRX (32 bpp, little-endian ZPixmap) -> PNG RGB.
fn encode_png(bgrx: &[u8], w: u32, h: u32, c: png::Compression) -> Vec<u8> {
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for px in bgrx.chunks_exact(4).take((w * h) as usize) {
        rgb.extend_from_slice(&[px[2], px[1], px[0]]);
    }
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(c);
        let mut wr = e.write_header().unwrap();
        wr.write_image_data(&rgb).unwrap();
    }
    out
}

fn push(s: &mut Samples, k: &str, v: f64) {
    s.entry(k.into()).or_default().push(v);
}

fn write(out: &str, s: &Samples) -> R<()> {
    std::fs::write(out, serde_json::to_vec_pretty(&serde_json::json!({ "samples_ms": s }))?)?;
    println!("wrote {out}");
    Ok(())
}

fn capture(n: usize, out: &str) -> R<()> {
    let mut s = Samples::new();
    let t = Instant::now();
    let (c, screen) = x11rb::connect(None)?;
    push(&mut s, "x_connect", ms(t));
    let root = c.setup().roots[screen].root;
    let (w, h) = {
        let r = &c.setup().roots[screen];
        (r.width_in_pixels as u32, r.height_in_pixels as u32)
    };
    let mut last = vec![];
    for i in 0..(n + 2) {
        let t = Instant::now();
        let img = c
            .get_image(ImageFormat::Z_PIXMAP, root, 0, 0, w as u16, h as u16, !0)?
            .reply()?;
        if i >= 2 {
            push(&mut s, "xgetimage_root", ms(t));
        }
        last = img.data;
    }
    for i in 0..(n + 1) {
        let t = Instant::now();
        let p = encode_png(&last, w, h, png::Compression::Fast);
        if i >= 1 {
            push(&mut s, "png_encode_fast", ms(t));
            push(&mut s, "png_fast_bytes", p.len() as f64);
        }
        let t = Instant::now();
        let p = encode_png(&last, w, h, png::Compression::Default);
        if i >= 1 {
            push(&mut s, "png_encode_default", ms(t));
            push(&mut s, "png_default_bytes", p.len() as f64);
        }
    }
    // noisy upper bound: pseudo-random pixels
    let mut x: u32 = 2463534242;
    let noisy: Vec<u8> = (0..last.len())
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect();
    for _ in 0..n.min(10) {
        let t = Instant::now();
        let p = encode_png(&noisy, w, h, png::Compression::Fast);
        push(&mut s, "png_encode_fast_noisy", ms(t));
        push(&mut s, "png_fast_noisy_bytes", p.len() as f64);
    }
    // end-to-end in-process screenshot (capture + fast encode)
    for _ in 0..n {
        let t = Instant::now();
        let img = c
            .get_image(ImageFormat::Z_PIXMAP, root, 0, 0, w as u16, h as u16, !0)?
            .reply()?;
        let _p = encode_png(&img.data, w, h, png::Compression::Fast);
        push(&mut s, "inproc_screenshot_fast", ms(t));
    }
    write(out, &s)
}

fn fb(path: &str, n: usize, out: &str) -> R<()> {
    let mut s = Samples::new();
    let be = |b: &[u8], i: usize| u32::from_be_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
    let mut px = vec![];
    let (mut w, mut h) = (0, 0);
    for i in 0..(n + 1) {
        let t = Instant::now();
        let d = std::fs::read(path)?;
        let hs = be(&d, 0) as usize;
        w = be(&d, 4);
        h = be(&d, 5);
        let ncolors = be(&d, 19) as usize;
        let bpl = be(&d, 12) as usize;
        let off = hs + ncolors * 12;
        // keep 4 bytes per pixel rows (bpl may equal w*4)
        px = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h as usize {
            px.extend_from_slice(&d[off + row * bpl..off + row * bpl + (w as usize) * 4]);
        }
        if i >= 1 {
            push(&mut s, "fb_read_parse", ms(t));
        }
    }
    for _ in 0..n {
        let t = Instant::now();
        let d = std::fs::read(path)?;
        let hs = be(&d, 0) as usize;
        let ncolors = be(&d, 19) as usize;
        let off = hs + ncolors * 12;
        let p = encode_png(&d[off..], w, h, png::Compression::Fast);
        push(&mut s, "fb_screenshot_fast", ms(t));
        push(&mut s, "fb_png_bytes", p.len() as f64);
    }
    let _ = px;
    write(out, &s)
}

fn count_clicks(log: &str) -> usize {
    std::fs::read_to_string(log)
        .map(|t| t.lines().filter(|l| l.contains("button-click")).count())
        .unwrap_or(0)
}

fn tap(n: usize, x: i16, y: i16, log: &str, out: &str) -> R<()> {
    let mut s = Samples::new();
    let (c, screen) = x11rb::connect(None)?;
    let root = c.setup().roots[screen].root;
    let mut seen = count_clicks(log);
    let mut missed = 0;
    for _ in 0..n {
        let t = Instant::now();
        c.xtest_fake_input(6, 0, 0, root, x, y, 0)?; // MotionNotify
        c.xtest_fake_input(4, 1, 0, root, 0, 0, 0)?; // ButtonPress 1
        c.xtest_fake_input(5, 1, 0, root, 0, 0, 0)?; // ButtonRelease 1
        c.get_input_focus()?.reply()?; // round trip: server processed the events
        push(&mut s, "xtest_click_sync", ms(t));
        let dl = Instant::now() + Duration::from_secs(10);
        let mut got = false;
        while Instant::now() < dl {
            let k = count_clicks(log);
            if k > seen {
                seen = k;
                push(&mut s, "xtest_tap_to_app_event", ms(t));
                got = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        if !got {
            missed += 1;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    s.insert("missed_events".into(), vec![missed as f64]);
    write(out, &s)
}

fn typ(n: usize, text: &str, out: &str) -> R<()> {
    let mut s = Samples::new();
    let (c, _) = x11rb::connect(None)?;
    let min = c.setup().min_keycode;
    let max = c.setup().max_keycode;
    let map = c.get_keyboard_mapping(min, max - min + 1)?.reply()?;
    let per = map.keysyms_per_keycode as usize;
    let code_for = |ch: char| -> Option<u8> {
        let ks = ch as u32;
        (0..(max - min + 1) as usize)
            .find(|i| map.keysyms[i * per] == ks)
            .map(|i| min + i as u8)
    };
    let codes: Vec<u8> = text.chars().filter_map(code_for).collect();
    for _ in 0..n {
        let t = Instant::now();
        for &k in &codes {
            c.xtest_fake_input(2, k, 0, x11rb::NONE, 0, 0, 0)?;
            c.xtest_fake_input(3, k, 0, x11rb::NONE, 0, 0, 0)?;
        }
        c.get_input_focus()?.reply()?;
        push(&mut s, &format!("xtest_type_{}", codes.len()), ms(t));
        std::thread::sleep(Duration::from_millis(50));
    }
    write(out, &s)
}

fn main() -> R<()> {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(|s| s.as_str()) {
        Some("capture") => capture(a[2].parse()?, &a[3]),
        Some("fb") => fb(&a[2], a[3].parse()?, &a[4]),
        Some("tap") => tap(a[2].parse()?, a[3].parse()?, a[4].parse()?, &a[5], &a[6]),
        Some("type") => typ(a[2].parse()?, &a[3], &a[4]),
        _ => Err("usage: xperf capture|fb|tap|type ...".into()),
    }
}
