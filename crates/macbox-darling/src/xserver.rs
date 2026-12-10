//! In-process X11 access: screenshots with `GetImage` on the root window and input with the
//! XTEST extension, over a pure-Rust connection ([`x11rb`], no libxcb). This replaces one
//! `import` / `xdotool` process per operation.
//!
//! [`XServer`] is the seam: [`X11Server`] talks to a real server, [`FakeXServer`] records what
//! the backend sends (unit tests). [`XConnector`] opens connections for a display name.
//!
//! MIT-SHM is not used: the Xvfb the backend spawns runs with `-extension MIT-SHM` (Darling
//! apps need that, see [`crate::DarlingConfig::xvfb_disable_shm`]), and a 1280x800 `GetImage`
//! over the Unix socket takes a few milliseconds, small next to PNG encoding.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use macbox_core::{Error, Result};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::{self, ConnectionExt as _, ImageFormat, ImageOrder, MapState};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

use crate::frame::{zpixmap_to_rgb, Frame, PixelLayout, Rect};
use crate::keymap::{InputEvent, KeyMap};

/// A mapped top-level window: a child of the root on a bare X server, or a client from the
/// window manager's `_NET_CLIENT_LIST_STACKING` under a WM (e.g. runtime/desktop's xfwm4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: u32,
    /// `_NET_WM_NAME` or `WM_NAME` (may be empty).
    pub name: String,
    /// Position and size on the screen, clipped to it.
    pub rect: Rect,
}

/// The operations the backend needs from an X server. All calls block.
pub trait XServer: Send {
    /// Screen size in pixels.
    fn screen_size(&self) -> (u32, u32);
    /// Pixels of the root window in `rect` (must lie on the screen).
    fn capture(&mut self, rect: Rect) -> Result<Frame>;
    /// The core keyboard map.
    fn keymap(&mut self) -> Result<KeyMap>;
    /// Send XTEST events in order (flushing before each pause), then round-trip so the server
    /// has processed them all before this returns.
    fn send(&mut self, events: &[InputEvent]) -> Result<()>;
    /// Round trip (liveness check).
    fn sync(&mut self) -> Result<()>;
    /// Mapped (viewable) top-level windows, bottom to top. Under an EWMH window manager these
    /// are its client windows (not the frames it reparents them into), at their absolute
    /// position on the root; docks, desktops and the macbox shell are skipped.
    fn windows(&mut self) -> Result<Vec<WindowInfo>>;
}

/// Opens [`XServer`]s.
pub trait XConnector: Send + Sync {
    fn connect(&self, display: &str) -> Result<Box<dyn XServer>>;
}

/// Connects with [`X11Server::connect`].
#[derive(Debug, Clone, Copy, Default)]
pub struct X11Connector;

impl XConnector for X11Connector {
    fn connect(&self, display: &str) -> Result<Box<dyn XServer>> {
        Ok(Box::new(X11Server::connect(display)?))
    }
}

fn xerr(what: &str, e: impl std::fmt::Display) -> Error {
    Error::protocol(format!("X11 {what}: {e}"))
}

/// A real connection.
pub struct X11Server {
    conn: RustConnection,
    root: u32,
    width: u32,
    height: u32,
    layout: PixelLayout,
}

impl std::fmt::Debug for X11Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("X11Server")
            .field("root", &self.root)
            .field("size", &(self.width, self.height))
            .field("layout", &self.layout)
            .finish_non_exhaustive()
    }
}

impl X11Server {
    /// Connect to `display` (e.g. `":90"`) and check that XTEST is there.
    pub fn connect(display: &str) -> Result<Self> {
        let (conn, screen_num) =
            RustConnection::connect(Some(display)).map_err(|e| xerr("connect", e))?;
        let setup = conn.setup();
        let screen = setup
            .roots
            .get(screen_num)
            .ok_or_else(|| Error::protocol("X11: no such screen"))?;
        let depth = screen.root_depth;
        let format = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == depth)
            .ok_or_else(|| Error::protocol(format!("X11: no pixmap format for depth {depth}")))?;
        let visual = screen
            .allowed_depths
            .iter()
            .flat_map(|d| d.visuals.iter())
            .find(|v| v.visual_id == screen.root_visual)
            .ok_or_else(|| Error::protocol("X11: root visual not found"))?;
        let layout = PixelLayout {
            bits_per_pixel: format.bits_per_pixel,
            scanline_pad: format.scanline_pad,
            msb_first: setup.image_byte_order == ImageOrder::MSB_FIRST,
            red_mask: visual.red_mask,
            green_mask: visual.green_mask,
            blue_mask: visual.blue_mask,
        };
        let root = screen.root;
        let (width, height) = (
            u32::from(screen.width_in_pixels),
            u32::from(screen.height_in_pixels),
        );
        if conn
            .extension_information(x11rb::protocol::xtest::X11_EXTENSION_NAME)
            .map_err(|e| xerr("query XTEST", e))?
            .is_none()
        {
            return Err(Error::protocol("X11: the XTEST extension is not available"));
        }
        Ok(X11Server {
            conn,
            root,
            width,
            height,
            layout,
        })
    }

    /// `SetInputFocus` on the root child under the pointer (after the motion sent so far has
    /// been processed), if focus is elsewhere. No-op over the bare root.
    fn focus_under_pointer(&mut self) -> Result<()> {
        // A window manager (runtime/desktop's xfwm4) focuses on click itself; the root child
        // under the pointer is then its frame, which must not get the focus.
        if self.wm_running() {
            return Ok(());
        }
        let p = self
            .conn
            .query_pointer(self.root)
            .map_err(|e| xerr("QueryPointer", e))?
            .reply()
            .map_err(|e| xerr("QueryPointer", e))?;
        if p.child == x11rb::NONE {
            return Ok(());
        }
        let f = self
            .conn
            .get_input_focus()
            .map_err(|e| xerr("GetInputFocus", e))?
            .reply()
            .map_err(|e| xerr("GetInputFocus", e))?;
        if f.focus != p.child {
            self.conn
                .set_input_focus(xproto::InputFocus::PARENT, p.child, x11rb::CURRENT_TIME)
                .map_err(|e| xerr("SetInputFocus", e))?;
        }
        Ok(())
    }

    fn atom(&self, name: &[u8]) -> Option<u32> {
        self.conn
            .intern_atom(true, name)
            .ok()?
            .reply()
            .ok()
            .map(|r| r.atom)
            .filter(|a| *a != 0)
    }

    /// 32-bit list property of `w` (WINDOW or ATOM items), empty when missing.
    fn list_prop(&self, w: u32, prop: u32, ty: xproto::AtomEnum) -> Vec<u32> {
        self.conn
            .get_property(false, w, prop, ty, 0, 4096)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().map(|v| v.collect()))
            .unwrap_or_default()
    }

    /// Is an EWMH window manager running (`_NET_SUPPORTING_WM_CHECK` on the root names a
    /// window that names itself)?
    pub fn wm_running(&self) -> bool {
        let Some(check) = self.atom(b"_NET_SUPPORTING_WM_CHECK") else {
            return false;
        };
        let on_root = self.list_prop(self.root, check, xproto::AtomEnum::WINDOW);
        let Some(&w) = on_root.first() else {
            return false;
        };
        w != 0 && self.list_prop(w, check, xproto::AtomEnum::WINDOW).first() == Some(&w)
    }

    /// Client windows of the window manager, bottom to top, or `None` without a WM.
    fn wm_clients(&self) -> Option<Vec<u32>> {
        if !self.wm_running() {
            return None;
        }
        for name in [&b"_NET_CLIENT_LIST_STACKING"[..], b"_NET_CLIENT_LIST"] {
            if let Some(a) = self.atom(name) {
                let v = self.list_prop(self.root, a, xproto::AtomEnum::WINDOW);
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
        Some(Vec::new())
    }

    /// Clients that are not app windows: the macbox menu bar / dock (`WM_CLASS` macbox-shell)
    /// and EWMH docks / desktops.
    fn skip_client(&self, w: u32) -> bool {
        let class = self
            .conn
            .get_property(
                false,
                w,
                xproto::AtomEnum::WM_CLASS,
                xproto::AtomEnum::STRING,
                0,
                256,
            )
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).into_owned())
            .unwrap_or_default();
        if class.split('\0').any(|c| c == "macbox-shell") {
            return true;
        }
        let (Some(ty), Some(dock), Some(desk)) = (
            self.atom(b"_NET_WM_WINDOW_TYPE"),
            self.atom(b"_NET_WM_WINDOW_TYPE_DOCK"),
            self.atom(b"_NET_WM_WINDOW_TYPE_DESKTOP"),
        ) else {
            return false;
        };
        self.list_prop(w, ty, xproto::AtomEnum::ATOM)
            .iter()
            .any(|t| *t == dock || *t == desk)
    }

    /// The window that has X input focus (`0` none, `1` PointerRoot).
    pub fn input_focus(&mut self) -> Result<u32> {
        Ok(self
            .conn
            .get_input_focus()
            .map_err(|e| xerr("GetInputFocus", e))?
            .reply()
            .map_err(|e| xerr("GetInputFocus", e))?
            .focus)
    }

    fn window_name(&self, w: u32) -> String {
        let get = |prop: u32, ty: u32| -> Option<String> {
            let r = self
                .conn
                .get_property(false, w, prop, ty, 0, 1024)
                .ok()?
                .reply()
                .ok()?;
            (!r.value.is_empty()).then(|| String::from_utf8_lossy(&r.value).into_owned())
        };
        let net = self
            .conn
            .intern_atom(true, b"_NET_WM_NAME")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom)
            .filter(|a| *a != 0);
        let utf8 = self
            .conn
            .intern_atom(true, b"UTF8_STRING")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom)
            .filter(|a| *a != 0);
        if let (Some(n), Some(u)) = (net, utf8) {
            if let Some(s) = get(n, u) {
                return s;
            }
        }
        get(
            u32::from(xproto::AtomEnum::WM_NAME),
            u32::from(xproto::AtomEnum::ANY),
        )
        .unwrap_or_default()
    }
}

impl XServer for X11Server {
    fn screen_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn capture(&mut self, r: Rect) -> Result<Frame> {
        if r.width == 0
            || r.height == 0
            || r.x + r.width > self.width
            || r.y + r.height > self.height
        {
            return Err(Error::Config(format!(
                "capture rectangle {r:?} is not on the {}x{} screen",
                self.width, self.height
            )));
        }
        let reply = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                r.x as i16,
                r.y as i16,
                r.width as u16,
                r.height as u16,
                !0,
            )
            .map_err(|e| xerr("GetImage", e))?
            .reply()
            .map_err(|e| xerr("GetImage", e))?;
        zpixmap_to_rgb(&reply.data, r.width, r.height, &self.layout)
    }

    fn keymap(&mut self) -> Result<KeyMap> {
        let setup = self.conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let reply = self
            .conn
            .get_keyboard_mapping(min, max - min + 1)
            .map_err(|e| xerr("GetKeyboardMapping", e))?
            .reply()
            .map_err(|e| xerr("GetKeyboardMapping", e))?;
        Ok(KeyMap {
            min_keycode: min,
            keysyms_per_keycode: reply.keysyms_per_keycode,
            keysyms: reply.keysyms,
        })
    }

    fn send(&mut self, events: &[InputEvent]) -> Result<()> {
        for ev in events {
            let (ty, detail, x, y) = match *ev {
                InputEvent::Motion { x, y } => (xproto::MOTION_NOTIFY_EVENT, 0u8, x, y),
                InputEvent::Button { button, press } => (
                    if press {
                        xproto::BUTTON_PRESS_EVENT
                    } else {
                        xproto::BUTTON_RELEASE_EVENT
                    },
                    button,
                    0,
                    0,
                ),
                InputEvent::Key { keycode, press } => (
                    if press {
                        xproto::KEY_PRESS_EVENT
                    } else {
                        xproto::KEY_RELEASE_EVENT
                    },
                    keycode,
                    0,
                    0,
                ),
                InputEvent::Pause(d) => {
                    self.conn.flush().map_err(|e| xerr("flush", e))?;
                    std::thread::sleep(d);
                    continue;
                }
                InputEvent::FocusUnderPointer => {
                    self.focus_under_pointer()?;
                    continue;
                }
            };
            self.conn
                .xtest_fake_input(ty, detail, x11rb::CURRENT_TIME, self.root, x, y, 0)
                .map_err(|e| xerr("XTestFakeInput", e))?;
        }
        self.sync()
    }

    fn sync(&mut self) -> Result<()> {
        self.conn
            .get_input_focus()
            .map_err(|e| xerr("sync", e))?
            .reply()
            .map_err(|e| xerr("sync", e))?;
        Ok(())
    }

    fn windows(&mut self) -> Result<Vec<WindowInfo>> {
        let managed = self.wm_clients();
        let list = match &managed {
            Some(clients) => clients
                .iter()
                .copied()
                .filter(|w| !self.skip_client(*w))
                .collect(),
            None => {
                self.conn
                    .query_tree(self.root)
                    .map_err(|e| xerr("QueryTree", e))?
                    .reply()
                    .map_err(|e| xerr("QueryTree", e))?
                    .children
            }
        };
        // Pipeline the per-window requests: one round trip for all of them. Under a WM the
        // client is a child of its frame, so its absolute origin comes from
        // TranslateCoordinates (GetGeometry is relative to the frame).
        let mut cookies = Vec::with_capacity(list.len());
        for &w in &list {
            let a = self
                .conn
                .get_window_attributes(w)
                .map_err(|e| xerr("GetWindowAttributes", e))?;
            let g = self
                .conn
                .get_geometry(w)
                .map_err(|e| xerr("GetGeometry", e))?;
            let t = match managed {
                Some(_) => Some(
                    self.conn
                        .translate_coordinates(w, self.root, 0, 0)
                        .map_err(|e| xerr("TranslateCoordinates", e))?,
                ),
                None => None,
            };
            cookies.push((w, a, g, t));
        }
        let mut out = Vec::new();
        for (w, a, g, t) in cookies {
            // A window can vanish between listing it and these replies: skip it.
            let (Ok(a), Ok(g)) = (a.reply(), g.reply()) else {
                continue;
            };
            if a.map_state != MapState::VIEWABLE || a.class == xproto::WindowClass::INPUT_ONLY {
                continue;
            }
            let (ox, oy, border) = match t {
                Some(t) => match t.reply() {
                    // The translated origin is inside the border already.
                    Ok(r) => (i32::from(r.dst_x), i32::from(r.dst_y), 0),
                    Err(_) => continue,
                },
                None => (
                    i32::from(g.x),
                    i32::from(g.y),
                    2 * i32::from(g.border_width),
                ),
            };
            let x0 = ox.clamp(0, self.width as i32) as u32;
            let y0 = oy.clamp(0, self.height as i32) as u32;
            let x1 = (ox + i32::from(g.width) + border).clamp(0, self.width as i32) as u32;
            let y1 = (oy + i32::from(g.height) + border).clamp(0, self.height as i32) as u32;
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            out.push(WindowInfo {
                id: w,
                name: String::new(),
                rect: Rect {
                    x: x0,
                    y: y0,
                    width: x1 - x0,
                    height: y1 - y0,
                },
            });
        }
        for w in &mut out {
            w.name = self.window_name(w.id);
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------------------------
// Fake for tests.

/// What a [`FakeXServer`] saw, shared with the test.
#[derive(Debug, Default)]
pub struct FakeXLog {
    /// Every display connected to, in order.
    pub connects: Vec<String>,
    /// Every event sent (pauses included).
    pub events: Vec<InputEvent>,
    /// Number of captures.
    pub captures: usize,
    /// Fail the next N operations (any of capture/keymap/send/sync).
    pub fail_next: usize,
    /// Refuse connections.
    pub refuse: bool,
}

/// A fake X server: `width` x `height` screen with a deterministic gradient image, the keymap
/// of [`crate::keymap::sample_us_keymap`], and the windows in `windows`.
#[derive(Clone)]
pub struct FakeXServer {
    pub log: Arc<Mutex<FakeXLog>>,
    pub width: u32,
    pub height: u32,
    pub windows: Arc<Mutex<Vec<WindowInfo>>>,
}

impl Default for FakeXServer {
    fn default() -> Self {
        FakeXServer {
            log: Arc::default(),
            width: 1280,
            height: 800,
            windows: Arc::default(),
        }
    }
}

impl FakeXServer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The fake's full-screen image.
    pub fn image(&self) -> Frame {
        let mut rgb = Vec::with_capacity((self.width * self.height * 3) as usize);
        for y in 0..self.height {
            for x in 0..self.width {
                rgb.extend_from_slice(&[x as u8, y as u8, (x ^ y) as u8]);
            }
        }
        Frame {
            width: self.width,
            height: self.height,
            rgb,
        }
    }

    fn check(&self) -> Result<()> {
        let mut l = self.log.lock().unwrap();
        if l.fail_next > 0 {
            l.fail_next -= 1;
            return Err(Error::protocol("fake X: broken connection"));
        }
        Ok(())
    }

    pub fn events(&self) -> Vec<InputEvent> {
        self.log.lock().unwrap().events.clone()
    }
}

impl XConnector for FakeXServer {
    fn connect(&self, display: &str) -> Result<Box<dyn XServer>> {
        let mut l = self.log.lock().unwrap();
        l.connects.push(display.to_string());
        if l.refuse {
            return Err(Error::protocol("fake X: connection refused"));
        }
        Ok(Box::new(self.clone()))
    }
}

impl XServer for FakeXServer {
    fn screen_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    fn capture(&mut self, rect: Rect) -> Result<Frame> {
        self.check()?;
        self.log.lock().unwrap().captures += 1;
        Ok(self.image().crop(rect))
    }
    fn keymap(&mut self) -> Result<KeyMap> {
        self.check()?;
        Ok(crate::keymap::sample_us_keymap())
    }
    fn send(&mut self, events: &[InputEvent]) -> Result<()> {
        self.check()?;
        self.log.lock().unwrap().events.extend_from_slice(events);
        Ok(())
    }
    fn sync(&mut self) -> Result<()> {
        self.check()
    }
    fn windows(&mut self) -> Result<Vec<WindowInfo>> {
        self.check()?;
        Ok(self.windows.lock().unwrap().clone())
    }
}

/// Poll intervals for waits that have no event to block on: start short, grow to a cap.
#[derive(Debug, Clone)]
pub struct Backoff {
    next: Duration,
    max: Duration,
}

impl Backoff {
    /// 2 ms, doubling, capped at `max`.
    pub fn new(max: Duration) -> Self {
        Backoff {
            next: Duration::from_millis(2).min(max),
            max,
        }
    }

    /// The next delay.
    pub fn next_delay(&mut self) -> Duration {
        let d = self.next;
        self.next = (self.next * 2).min(self.max);
        d
    }

    /// Sleep for the next delay (async).
    pub async fn wait(&mut self) {
        tokio::time::sleep(self.next_delay()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_to_cap() {
        let mut b = Backoff::new(Duration::from_millis(20));
        let v: Vec<u128> = (0..6).map(|_| b.next_delay().as_millis()).collect();
        assert_eq!(v, [2, 4, 8, 16, 20, 20]);
    }

    #[test]
    fn fake_server_records_and_fails_on_demand() {
        let f = FakeXServer::new();
        let mut x = f.connect(":7").unwrap();
        assert_eq!(x.screen_size(), (1280, 800));
        let r = Rect {
            x: 10,
            y: 20,
            width: 3,
            height: 2,
        };
        let fr = x.capture(r).unwrap();
        assert_eq!(&fr.rgb[..3], &[10, 20, 10 ^ 20]);
        x.send(&[InputEvent::Motion { x: 1, y: 2 }]).unwrap();
        f.log.lock().unwrap().fail_next = 1;
        assert!(x.sync().is_err());
        assert!(x.sync().is_ok());
        assert_eq!(f.events(), [InputEvent::Motion { x: 1, y: 2 }]);
        assert_eq!(f.log.lock().unwrap().connects, [":7"]);
        f.log.lock().unwrap().refuse = true;
        assert!(f.connect(":7").is_err());
    }
}
