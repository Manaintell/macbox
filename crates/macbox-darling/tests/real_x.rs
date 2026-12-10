//! Real-X tests (need `Xvfb`, and ImageMagick `import` for the equivalence check). Ignored by
//! default; run them on a Linux host such as the E2B `macbox-darling` template:
//!
//! ```text
//! cargo test -p macbox-darling --test real_x -- --ignored
//! ```

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use macbox_darling::frame::{decode_png_rgba, Rect};
use macbox_darling::keymap::{self, InputEvent};
use macbox_darling::xserver::{X11Server, XServer};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, CreateWindowAux, WindowClass};
use x11rb::rust_connection::RustConnection;

struct Xvfb(Child, String);

impl Drop for Xvfb {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn xvfb(n: u32) -> Xvfb {
    let child = Command::new("Xvfb")
        .args([
            &format!(":{n}"),
            "-screen",
            "0",
            "640x480x24",
            "-nolisten",
            "tcp",
            "-extension",
            "MIT-SHM",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("Xvfb");
    let t = Instant::now();
    while !std::path::Path::new(&format!("/tmp/.X11-unix/X{n}")).exists() {
        assert!(t.elapsed() < Duration::from_secs(10), "Xvfb did not start");
        std::thread::sleep(Duration::from_millis(10));
    }
    Xvfb(child, format!(":{n}"))
}

/// A red 100x50 window at (10,20) and a green 30x30 one at (200,100), mapped.
fn draw(display: &str) -> RustConnection {
    let (c, s) = RustConnection::connect(Some(display)).unwrap();
    let root = c.setup().roots[s].root;
    for (x, y, w, h, px) in [(10, 20, 100, 50, 0xff0000u32), (200, 100, 30, 30, 0x00ff00)] {
        let id = c.generate_id().unwrap();
        c.create_window(
            0,
            id,
            root,
            x,
            y,
            w,
            h,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().background_pixel(px),
        )
        .unwrap();
        c.map_window(id).unwrap();
    }
    c.flush().unwrap();
    c.get_input_focus().unwrap().reply().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    c
}

#[test]
#[ignore = "needs Xvfb and ImageMagick import"]
fn capture_matches_imagemagick_import() {
    let x = xvfb(171);
    let _keep = draw(&x.1);
    let mut s = X11Server::connect(&x.1).unwrap();
    assert_eq!(s.screen_size(), (640, 480));
    let frame = s
        .capture(Rect {
            x: 0,
            y: 0,
            width: 640,
            height: 480,
        })
        .unwrap();
    let px = |x: usize, y: usize| &frame.rgb[(y * 640 + x) * 3..(y * 640 + x) * 3 + 3];
    assert_eq!(px(15, 25), [255, 0, 0]);
    assert_eq!(px(210, 110), [0, 255, 0]);
    let out = Command::new("import")
        .args(["-window", "root", "png:-"])
        .env("DISPLAY", &x.1)
        .output()
        .unwrap();
    assert!(out.status.success());
    let (w, h, rgba) = decode_png_rgba(&out.stdout).unwrap();
    assert_eq!((w, h), (640, 480));
    assert!(
        rgba == frame.to_rgba(),
        "in-process capture differs from import"
    );
    let (_, _, ours) = decode_png_rgba(&frame.to_png().unwrap()).unwrap();
    assert!(ours == rgba);
    // Windows: both mapped children, with their rectangles.
    let wins = s.windows().unwrap();
    assert!(wins.iter().any(|w| w.rect
        == Rect {
            x: 10,
            y: 20,
            width: 100,
            height: 50
        }));
}

#[test]
#[ignore = "needs Xvfb"]
fn xtest_moves_pointer_and_presses_keys() {
    let x = xvfb(172);
    let (c, scr) = RustConnection::connect(Some(&x.1)).unwrap();
    let root = c.setup().roots[scr].root;
    let mut s = X11Server::connect(&x.1).unwrap();
    s.send(&keymap::tap_plan(123, 45).unwrap()).unwrap();
    let p = c.query_pointer(root).unwrap().reply().unwrap();
    assert_eq!((p.root_x, p.root_y), (123, 45));
    // Hold Shift_L through XTEST and observe it in the server's keymap state.
    let map = s.keymap().unwrap();
    let (shift, _) = map
        .lookup(keymap::XK_SHIFT_L)
        .expect("Shift_L on the default map");
    s.send(&[InputEvent::Key {
        keycode: shift,
        press: true,
    }])
    .unwrap();
    let keys = c.query_keymap().unwrap().reply().unwrap().keys;
    assert!(
        keys[shift as usize / 8] & (1 << (shift % 8)) != 0,
        "Shift_L down"
    );
    s.send(&[InputEvent::Key {
        keycode: shift,
        press: false,
    }])
    .unwrap();
    // Every printable ASCII character is typeable with the default map.
    let ascii: String = (0x20u8..0x7f).map(char::from).collect();
    assert!(keymap::type_plan(&map, &ascii, Duration::ZERO).is_some());
}
