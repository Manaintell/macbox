//! Pure argv builders for every external program the backend runs. No I/O here, so all of it
//! is unit-tested.
//!
//! Coordinates are X screen pixels. Xvfb has no HiDPI scaling, so one macOS point == one pixel
//! (a 1x display), and [`Point`]s passed to tap/swipe are pixels of the screenshot.

use std::path::Path;

use macbox_core::{Error, Point, Result};

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// `Xvfb :<n> -screen 0 <w>x<h>x<d> -nolisten tcp [-extension MIT-SHM]`.
pub fn xvfb(
    bin: &Path,
    display_num: u32,
    screen: (u32, u32, u32),
    disable_shm: bool,
) -> Vec<String> {
    let mut v = vec![
        s(bin),
        format!(":{display_num}"),
        "-screen".into(),
        "0".into(),
        format!("{}x{}x{}", screen.0, screen.1, screen.2),
        "-nolisten".into(),
        "tcp".into(),
    ];
    if disable_shm {
        // `-extension NAME` disables an extension (Xserver(1)).
        v.push("-extension".into());
        v.push("MIT-SHM".into());
    }
    v
}

/// Warm-up command run by `boot`: `darling shell /bin/sh -c true`.
///
/// Note: Darling's userland has no `/bin/true` (verified: `darling shell /bin/true` exits 127
/// with "/bin/bash: /bin/true: No such file or directory"), so we go through `/bin/sh`.
/// The first invocation in a fresh prefix prints "Setting up a new Darling prefix at ..." and
/// took 2.6 s (fresh prefix, E2B 2-vCPU sandbox). stdin is always /dev/null.
pub fn darling_warm(darling: &Path) -> Vec<String> {
    vec![
        s(darling),
        "shell".into(),
        "/bin/sh".into(),
        "-c".into(),
        "true".into(),
    ]
}

/// `darling shell /bin/sh -c <script>`; `script` is passed verbatim as one argument to
/// `/bin/sh -c` inside Darling (Darling's userland has `kill` and `ps`, but no `pkill`).
pub fn darling_sh(darling: &Path, script: &str) -> Vec<String> {
    vec![
        s(darling),
        "shell".into(),
        "/bin/sh".into(),
        "-c".into(),
        script.to_string(),
    ]
}

/// ImageMagick screenshot of the whole X screen as PNG on stdout.
pub fn screenshot(import: &Path) -> Vec<String> {
    vec![s(import), "-window".into(), "root".into(), "png:-".into()]
}

/// Convert a point to integer pixels, rejecting NaN/inf/negative values.
pub fn pixel(p: Point) -> Result<(i64, i64)> {
    if !p.x.is_finite() || !p.y.is_finite() || p.x < 0.0 || p.y < 0.0 || p.x > 1e6 || p.y > 1e6 {
        return Err(Error::Config(format!(
            "invalid point ({}, {}): must be finite, >= 0 pixels",
            p.x, p.y
        )));
    }
    Ok((p.x.round() as i64, p.y.round() as i64))
}

/// `xdotool mousemove X Y click 1`.
pub fn tap(xdotool: &Path, at: Point) -> Result<Vec<String>> {
    let (x, y) = pixel(at)?;
    Ok(vec![
        s(xdotool),
        "mousemove".into(),
        x.to_string(),
        y.to_string(),
        "click".into(),
        "1".into(),
    ])
}

/// Number of intermediate pointer moves for a drag of `duration` seconds (~60 Hz, 2..=240).
pub fn swipe_steps(duration: f64) -> usize {
    if !duration.is_finite() || duration <= 0.0 {
        return 2;
    }
    ((duration.min(10.0) * 60.0).round() as usize).clamp(2, 240)
}

/// One chained xdotool invocation for a press-drag-release:
/// `xdotool mousemove x0 y0 mousedown 1 (sleep dt mousemove xi yi)* mouseup 1`.
pub fn swipe(xdotool: &Path, from: Point, to: Point, duration: f64) -> Result<Vec<String>> {
    let (x0, y0) = pixel(from)?;
    let (x1, y1) = pixel(to)?;
    let steps = swipe_steps(duration);
    let dur = if duration.is_finite() {
        duration.clamp(0.0, 10.0)
    } else {
        0.0
    };
    let dt = dur / steps as f64;
    let mut v = vec![
        s(xdotool),
        "mousemove".into(),
        x0.to_string(),
        y0.to_string(),
        "mousedown".into(),
        "1".into(),
    ];
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let x = (x0 as f64 + (x1 - x0) as f64 * t).round() as i64;
        let y = (y0 as f64 + (y1 - y0) as f64 * t).round() as i64;
        if dt > 0.0 {
            v.push("sleep".into());
            v.push(format!("{dt:.3}"));
        }
        v.push("mousemove".into());
        v.push(x.to_string());
        v.push(y.to_string());
    }
    v.push("mouseup".into());
    v.push("1".into());
    Ok(v)
}

/// `xdotool type --delay <ms> -- <text>` (`--` so text starting with `-` is not an option).
pub fn type_text(xdotool: &Path, text: &str, delay_ms: u32) -> Vec<String> {
    vec![
        s(xdotool),
        "type".into(),
        "--delay".into(),
        delay_ms.to_string(),
        "--".into(),
        text.to_string(),
    ]
}

/// `xdotool key <keysym>`.
pub fn key(xdotool: &Path, keysym: &str) -> Vec<String> {
    vec![s(xdotool), "key".into(), keysym.to_string()]
}

/// Map a `press_button` name to an X keysym (or a `mod+key` chord).
///
/// A Mac has no home/power/volume buttons an app can see, so those return
/// [`Error::Unsupported`]-worthy `None`. Keyboard keys are accepted by friendly name
/// ("return", "escape", "tab", "backspace", "delete", "space", "up", "down", "left", "right",
/// "home"-as-key is not mapped to avoid confusion with the iOS home button) and raw keysyms /
/// chords made of `[A-Za-z0-9_+]` (e.g. `"ctrl+a"`, `"super+q"`, `"F5"`) pass through.
pub fn button_keysym(button: &str) -> Option<String> {
    let b = button.trim();
    let named = match b.to_ascii_lowercase().as_str() {
        "home" | "power" | "lock" | "volume-up" | "volume-down" | "volumeup" | "volumedown"
        | "siri" | "" => return None,
        "return" | "enter" => "Return",
        "escape" | "esc" => "Escape",
        "tab" => "Tab",
        "backspace" => "BackSpace",
        "delete" | "forward-delete" => "Delete",
        "space" => "space",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "page-up" | "pageup" => "Prior",
        "page-down" | "pagedown" => "Next",
        _ => {
            if b.len() <= 64
                && b.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '+')
                && !b.starts_with('+')
            {
                return Some(b.to_string());
            }
            return None;
        }
    };
    Some(named.to_string())
}

/// `unzip -Z1 <zip>`: list entry names, one per line.
pub fn unzip_list(unzip: &Path, zip: &Path) -> Vec<String> {
    vec![s(unzip), "-Z1".into(), s(zip)]
}

/// `unzip -q -o <zip> -d <dest>`.
pub fn unzip_extract(unzip: &Path, zip: &Path, dest: &Path) -> Vec<String> {
    vec![
        s(unzip),
        "-q".into(),
        "-o".into(),
        s(zip),
        "-d".into(),
        s(dest),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[test]
    fn xvfb_args() {
        assert_eq!(
            xvfb(Path::new("Xvfb"), 91, (1280, 800, 24), true),
            [
                "Xvfb",
                ":91",
                "-screen",
                "0",
                "1280x800x24",
                "-nolisten",
                "tcp",
                "-extension",
                "MIT-SHM"
            ]
        );
        assert_eq!(
            xvfb(Path::new("/usr/bin/Xvfb"), 3, (640, 480, 16), false).len(),
            7
        );
    }

    #[test]
    fn darling_args() {
        assert_eq!(
            darling_warm(Path::new("darling")),
            ["darling", "shell", "/bin/sh", "-c", "true"]
        );
        assert_eq!(
            darling_sh(Path::new("d"), "echo 'a b'"),
            ["d", "shell", "/bin/sh", "-c", "echo 'a b'"]
        );
    }

    #[test]
    fn screenshot_args() {
        assert_eq!(
            screenshot(Path::new("import")),
            ["import", "-window", "root", "png:-"]
        );
    }

    #[test]
    fn tap_args_and_validation() {
        assert_eq!(
            tap(Path::new("xdotool"), p(10.4, 20.6)).unwrap(),
            ["xdotool", "mousemove", "10", "21", "click", "1"]
        );
        assert!(tap(Path::new("xdotool"), p(f64::NAN, 1.0)).is_err());
        assert!(tap(Path::new("xdotool"), p(-1.0, 1.0)).is_err());
        assert!(tap(Path::new("xdotool"), p(1.0, f64::INFINITY)).is_err());
    }

    #[test]
    fn swipe_args() {
        let v = swipe(Path::new("xdotool"), p(0.0, 0.0), p(100.0, 50.0), 0.0).unwrap();
        assert_eq!(
            v,
            [
                "xdotool",
                "mousemove",
                "0",
                "0",
                "mousedown",
                "1",
                "mousemove",
                "50",
                "25",
                "mousemove",
                "100",
                "50",
                "mouseup",
                "1"
            ]
        );
        let v = swipe(Path::new("x"), p(0.0, 0.0), p(60.0, 0.0), 0.5).unwrap();
        assert_eq!(swipe_steps(0.5), 30);
        assert_eq!(v.iter().filter(|a| *a == "sleep").count(), 30);
        assert_eq!(v.iter().filter(|a| *a == "mousemove").count(), 31);
        assert!(v.contains(&"0.017".to_string()));
        assert_eq!(&v[v.len() - 4..], ["60", "0", "mouseup", "1"]);
        assert!(swipe(Path::new("x"), p(0.0, 0.0), p(f64::NAN, 0.0), 1.0).is_err());
    }

    #[test]
    fn swipe_steps_bounded() {
        assert_eq!(swipe_steps(f64::NAN), 2);
        assert_eq!(swipe_steps(-3.0), 2);
        assert_eq!(swipe_steps(0.01), 2);
        assert_eq!(swipe_steps(1000.0), 240);
    }

    #[test]
    fn type_and_key_args() {
        assert_eq!(
            type_text(Path::new("xdotool"), "-n hi", 12),
            ["xdotool", "type", "--delay", "12", "--", "-n hi"]
        );
        assert_eq!(
            key(Path::new("xdotool"), "Return"),
            ["xdotool", "key", "Return"]
        );
    }

    #[test]
    fn button_mapping() {
        assert_eq!(button_keysym("enter").as_deref(), Some("Return"));
        assert_eq!(button_keysym("Escape").as_deref(), Some("Escape"));
        assert_eq!(button_keysym("ctrl+a").as_deref(), Some("ctrl+a"));
        assert_eq!(button_keysym("F5").as_deref(), Some("F5"));
        assert_eq!(button_keysym("home"), None);
        assert_eq!(button_keysym("volume-up"), None);
        assert_eq!(button_keysym("rm -rf"), None);
        assert_eq!(button_keysym("--help"), None);
        assert_eq!(button_keysym("+a"), None);
    }

    #[test]
    fn unzip_args() {
        assert_eq!(
            unzip_list(Path::new("unzip"), Path::new("/a.zip")),
            ["unzip", "-Z1", "/a.zip"]
        );
        assert_eq!(
            unzip_extract(Path::new("unzip"), Path::new("/a.zip"), Path::new("/d")),
            ["unzip", "-q", "-o", "/a.zip", "-d", "/d"]
        );
    }
}
