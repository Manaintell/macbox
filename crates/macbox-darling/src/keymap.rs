//! Keysyms, the server keyboard map and the key-event plans that reproduce `xdotool type` /
//! `xdotool key` over XTEST. Pure; [`crate::xserver`] sends the events.
//!
//! What is mirrored from xdotool (v3, `xdo.c`):
//! - a character becomes the keysym of the same code point (Latin-1 directly, other Unicode as
//!   `0x0100_0000 | cp`); `'\n'` is `Return` and `'\t'` is `Tab`;
//! - the keycode is the *first* keycode (ascending) whose group-1 level 0 or 1 carries the
//!   keysym; level 1 is typed with `Shift_L` held;
//! - chords (`ctrl+shift+a`) press their keys in order and release them in reverse; the
//!   modifier names `ctrl`/`control`/`shift`/`alt`/`meta`/`super` map to the `_L` keysyms.
//!
//! Characters or keysym names that cannot be resolved here give `None`, and the backend then
//! runs xdotool for that call (xdotool can temporarily remap a spare keycode; we do not).

use std::time::Duration;

/// `NoSymbol`.
pub const NO_SYMBOL: u32 = 0;
pub const XK_SHIFT_L: u32 = 0xffe1;

/// One XTEST action (or a pause between actions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    /// Absolute pointer motion on the root window.
    Motion {
        x: i16,
        y: i16,
    },
    Button {
        button: u8,
        press: bool,
    },
    Key {
        keycode: u8,
        press: bool,
    },
    /// Flush what was sent so far, then sleep.
    Pause(Duration),
    /// Give X input focus to the top-level window under the pointer, unless it already has it
    /// (what a click-to-focus window manager does; Xvfb has none).
    FocusUnderPointer,
}

/// The core keyboard mapping (`GetKeyboardMapping` for every keycode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyMap {
    pub min_keycode: u8,
    pub keysyms_per_keycode: u8,
    /// `(max - min + 1) * keysyms_per_keycode` keysyms.
    pub keysyms: Vec<u32>,
}

impl KeyMap {
    fn per(&self) -> usize {
        self.keysyms_per_keycode.max(1) as usize
    }

    /// Group-1 levels 0 and 1 of `keycode`, with the core-protocol rule that a single lowercase
    /// letter implies its uppercase at level 1.
    fn levels(&self, keycode: u8) -> [u32; 2] {
        let i = (keycode - self.min_keycode) as usize * self.per();
        let k0 = self.keysyms.get(i).copied().unwrap_or(NO_SYMBOL);
        let k1 = if self.per() > 1 {
            self.keysyms.get(i + 1).copied().unwrap_or(NO_SYMBOL)
        } else {
            NO_SYMBOL
        };
        if k1 == NO_SYMBOL {
            let upper = upper_latin(k0);
            if upper != k0 {
                return [k0, upper];
            }
        }
        [k0, k1]
    }

    /// `(keycode, needs_shift)` for `keysym`: the first keycode carrying it at level 0 or 1.
    pub fn lookup(&self, keysym: u32) -> Option<(u8, bool)> {
        if keysym == NO_SYMBOL || self.keysyms.is_empty() {
            return None;
        }
        let count = self.keysyms.len() / self.per();
        for n in 0..count {
            let code = self.min_keycode as usize + n;
            if code > 255 {
                break;
            }
            let code = code as u8;
            let [k0, k1] = self.levels(code);
            if k0 == keysym {
                return Some((code, false));
            }
            if k1 == keysym {
                return Some((code, true));
            }
        }
        None
    }
}

/// Uppercase of a Latin-1 letter keysym (identity otherwise).
fn upper_latin(k: u32) -> u32 {
    match k {
        0x61..=0x7a => k - 0x20,
        0xe0..=0xfe if k != 0xf7 => k - 0x20,
        _ => k,
    }
}

/// Keysym typed for a character (see the module docs).
pub fn char_keysym(c: char) -> u32 {
    match c {
        '\n' | '\r' => 0xff0d,
        '\t' => 0xff09,
        '\u{8}' => 0xff08,
        c if (0x20..=0x7e).contains(&(c as u32)) || (0xa0..=0xff).contains(&(c as u32)) => c as u32,
        c => 0x0100_0000 | c as u32,
    }
}

/// Keysym for a name as accepted by `xdotool key` (the subset we resolve in-process):
/// single characters, `F1`..`F35`, common function/navigation keys, modifiers and their
/// xdotool aliases. `None` => let xdotool handle it.
pub fn keysym_from_name(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.clone().next()) {
        let cp = c as u32;
        if (0x20..=0x7e).contains(&cp) {
            return Some(cp);
        }
        return None;
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=35).contains(&n) {
            return Some(0xffbe + n - 1);
        }
    }
    let k = match name {
        // xdotool aliases (case-insensitive in xdotool for these).
        n if n.eq_ignore_ascii_case("ctrl") || n.eq_ignore_ascii_case("control") => 0xffe3,
        n if n.eq_ignore_ascii_case("shift") => XK_SHIFT_L,
        n if n.eq_ignore_ascii_case("alt") => 0xffe9,
        n if n.eq_ignore_ascii_case("meta") => 0xffe7,
        n if n.eq_ignore_ascii_case("super") => 0xffeb,
        "Control_L" => 0xffe3,
        "Control_R" => 0xffe4,
        "Shift_L" => 0xffe1,
        "Shift_R" => 0xffe2,
        "Alt_L" => 0xffe9,
        "Alt_R" => 0xffea,
        "Meta_L" => 0xffe7,
        "Meta_R" => 0xffe8,
        "Super_L" => 0xffeb,
        "Super_R" => 0xffec,
        "Return" => 0xff0d,
        "Escape" => 0xff1b,
        "Tab" => 0xff09,
        "BackSpace" => 0xff08,
        "Delete" => 0xffff,
        "Insert" => 0xff63,
        "Home" => 0xff50,
        "End" => 0xff57,
        "Left" => 0xff51,
        "Up" => 0xff52,
        "Right" => 0xff53,
        "Down" => 0xff54,
        "Prior" | "Page_Up" => 0xff55,
        "Next" | "Page_Down" => 0xff56,
        "space" => 0x20,
        "minus" => 0x2d,
        "plus" => 0x2b,
        "equal" => 0x3d,
        "comma" => 0x2c,
        "period" => 0x2e,
        "slash" => 0x2f,
        "backslash" => 0x5c,
        "semicolon" => 0x3b,
        "apostrophe" => 0x27,
        "grave" => 0x60,
        "bracketleft" => 0x5b,
        "bracketright" => 0x5d,
        _ => return None,
    };
    Some(k)
}

fn key_down_up(events: &mut Vec<InputEvent>, keycode: u8, half_delay: Duration) {
    events.push(InputEvent::Key {
        keycode,
        press: true,
    });
    if !half_delay.is_zero() {
        events.push(InputEvent::Pause(half_delay));
    }
    events.push(InputEvent::Key {
        keycode,
        press: false,
    });
    if !half_delay.is_zero() {
        events.push(InputEvent::Pause(half_delay));
    }
}

/// Events typing `text` like `xdotool type --delay <delay>`: per character press, `delay/2`,
/// release, `delay/2`; `Shift_L` held around level-1 keysyms. `None` if a character is not on
/// the keyboard map (or the map has no `Shift_L` when one is needed).
pub fn type_plan(map: &KeyMap, text: &str, delay: Duration) -> Option<Vec<InputEvent>> {
    let half = delay / 2;
    let shift = map.lookup(XK_SHIFT_L).map(|(c, _)| c);
    let mut ev = Vec::with_capacity(text.len() * 6);
    for c in text.chars() {
        let (code, needs_shift) = map.lookup(char_keysym(c))?;
        if needs_shift {
            let s = shift?;
            ev.push(InputEvent::Key {
                keycode: s,
                press: true,
            });
            key_down_up(&mut ev, code, half);
            ev.push(InputEvent::Key {
                keycode: s,
                press: false,
            });
        } else {
            key_down_up(&mut ev, code, half);
        }
    }
    Some(ev)
}

/// Events for `xdotool key <chord>` (`a`, `Return`, `ctrl+a`, `ctrl+shift+Tab`): presses in
/// order (plus `Shift_L` for a level-1 final key, as xdotool does), releases in reverse.
pub fn chord_plan(map: &KeyMap, chord: &str) -> Option<Vec<InputEvent>> {
    let parts: Vec<&str> = chord.split('+').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let mut codes = Vec::new();
    for p in &parts {
        let (code, needs_shift) = map.lookup(keysym_from_name(p)?)?;
        if needs_shift {
            let s = map.lookup(XK_SHIFT_L)?.0;
            if !codes.contains(&s) {
                codes.push(s);
            }
        }
        codes.push(code);
    }
    let mut ev: Vec<InputEvent> = codes
        .iter()
        .map(|&keycode| InputEvent::Key {
            keycode,
            press: true,
        })
        .collect();
    ev.extend(codes.iter().rev().map(|&keycode| InputEvent::Key {
        keycode,
        press: false,
    }));
    Some(ev)
}

fn coord(x: i64, y: i64) -> Option<InputEvent> {
    Some(InputEvent::Motion {
        x: i16::try_from(x).ok()?,
        y: i16::try_from(y).ok()?,
    })
}

/// `xdotool mousemove X Y click 1`: move, press button 1, release it.
pub fn tap_plan(x: i64, y: i64) -> Option<Vec<InputEvent>> {
    Some(vec![
        coord(x, y)?,
        InputEvent::Button {
            button: 1,
            press: true,
        },
        InputEvent::Button {
            button: 1,
            press: false,
        },
    ])
}

/// The same press-drag-release as [`crate::argv::swipe`]: move to `from`, press button 1,
/// [`crate::argv::swipe_steps`] moves along the line each preceded by `duration / steps`, release.
pub fn swipe_plan(from: (i64, i64), to: (i64, i64), duration: f64) -> Option<Vec<InputEvent>> {
    let steps = crate::argv::swipe_steps(duration);
    let dur = if duration.is_finite() {
        duration.clamp(0.0, 10.0)
    } else {
        0.0
    };
    let dt = dur / steps as f64;
    let (x0, y0) = from;
    let (x1, y1) = to;
    let mut v = vec![
        coord(x0, y0)?,
        InputEvent::Button {
            button: 1,
            press: true,
        },
    ];
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let x = (x0 as f64 + (x1 - x0) as f64 * t).round() as i64;
        let y = (y0 as f64 + (y1 - y0) as f64 * t).round() as i64;
        if dt > 0.0 {
            v.push(InputEvent::Pause(Duration::from_secs_f64(dt)));
        }
        v.push(coord(x, y)?);
    }
    v.push(InputEvent::Button {
        button: 1,
        press: false,
    });
    Some(v)
}

/// A slice of the default Xvfb (xkb "us", evdev) core map, 4 keysyms per keycode; for tests
/// and fakes.
pub fn sample_us_keymap() -> KeyMap {
    let mut ks = vec![NO_SYMBOL; (255 - 8 + 1) * 4];
    let mut set = |code: usize, a: u32, b: u32| {
        let i = (code - 8) * 4;
        ks[i] = a;
        ks[i + 1] = b;
        ks[i + 2] = a;
        ks[i + 3] = b;
    };
    set(9, 0xff1b, 0); // Escape
    set(10, '1' as u32, '!' as u32);
    set(11, '2' as u32, '@' as u32);
    set(20, '-' as u32, '_' as u32);
    set(22, 0xff08, 0xff08); // BackSpace
    set(23, 0xff09, 0xfe20); // Tab, ISO_Left_Tab
    set(24, 'q' as u32, 'Q' as u32);
    set(36, 0xff0d, 0); // Return
    set(37, 0xffe3, 0); // Control_L
    set(38, 'a' as u32, 'A' as u32);
    set(50, XK_SHIFT_L, 0);
    set(59, ',' as u32, '<' as u32);
    set(65, ' ' as u32, 0);
    set(94, '<' as u32, '>' as u32);
    set(57, 'n' as u32, 0); // single lowercase: uppercase implied
    set(119, 0xffff, 0); // Delete
    set(111, 0xff52, 0); // Up
    KeyMap {
        min_keycode: 8,
        keysyms_per_keycode: 4,
        keysyms: ks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(keycode: u8, press: bool) -> InputEvent {
        InputEvent::Key { keycode, press }
    }

    #[test]
    fn lookup_levels_and_first_keycode() {
        let m = sample_us_keymap();
        assert_eq!(m.lookup('a' as u32), Some((38, false)));
        assert_eq!(m.lookup('A' as u32), Some((38, true)));
        assert_eq!(m.lookup('!' as u32), Some((10, true)));
        // '<' is on 59 (level 1) before 94 (level 0): first keycode wins, like xdotool.
        assert_eq!(m.lookup('<' as u32), Some((59, true)));
        assert_eq!(m.lookup('N' as u32), Some((57, true)));
        assert_eq!(m.lookup(0x0100_20ac), None); // €
        assert_eq!(m.lookup(NO_SYMBOL), None);
    }

    #[test]
    fn chars_and_names() {
        assert_eq!(char_keysym('a'), 0x61);
        assert_eq!(char_keysym('\n'), 0xff0d);
        assert_eq!(char_keysym('é'), 0xe9);
        assert_eq!(char_keysym('€'), 0x0100_20ac);
        assert_eq!(keysym_from_name("Return"), Some(0xff0d));
        assert_eq!(keysym_from_name("F5"), Some(0xffc2));
        assert_eq!(keysym_from_name("F35"), Some(0xffe0));
        assert_eq!(keysym_from_name("ctrl"), Some(0xffe3));
        assert_eq!(keysym_from_name("CTRL"), Some(0xffe3));
        assert_eq!(keysym_from_name("A"), Some(0x41));
        assert_eq!(keysym_from_name("XF86AudioPlay"), None);
        assert_eq!(keysym_from_name("F0"), None);
    }

    #[test]
    fn type_plan_shift_and_delay() {
        let m = sample_us_keymap();
        let p = type_plan(&m, "aA!", Duration::ZERO).unwrap();
        assert_eq!(
            p,
            [
                k(38, true),
                k(38, false),
                k(50, true),
                k(38, true),
                k(38, false),
                k(50, false),
                k(50, true),
                k(10, true),
                k(10, false),
                k(50, false),
            ]
        );
        let p = type_plan(&m, "a\n", Duration::from_millis(12)).unwrap();
        let six = InputEvent::Pause(Duration::from_millis(6));
        assert_eq!(
            p,
            [
                k(38, true),
                six,
                k(38, false),
                six,
                k(36, true),
                six,
                k(36, false),
                six
            ]
        );
        assert_eq!(type_plan(&m, "a€", Duration::ZERO), None);
        assert_eq!(type_plan(&m, "", Duration::ZERO), Some(vec![]));
    }

    #[test]
    fn pointer_plans_match_xdotool_argv() {
        let b = |press| InputEvent::Button { button: 1, press };
        assert_eq!(
            tap_plan(640, 436).unwrap(),
            [InputEvent::Motion { x: 640, y: 436 }, b(true), b(false)]
        );
        assert_eq!(tap_plan(40_000, 1), None);
        let p = swipe_plan((0, 0), (100, 50), 0.0).unwrap();
        assert_eq!(
            p,
            [
                InputEvent::Motion { x: 0, y: 0 },
                b(true),
                InputEvent::Motion { x: 50, y: 25 },
                InputEvent::Motion { x: 100, y: 50 },
                b(false)
            ]
        );
        // Same moves as the xdotool argv for a timed swipe.
        let p = swipe_plan((0, 0), (60, 0), 0.5).unwrap();
        let pt = |x, y| macbox_core::Point { x, y };
        let a = crate::argv::swipe(std::path::Path::new("x"), pt(0.0, 0.0), pt(60.0, 0.0), 0.5)
            .unwrap();
        let moves_argv = a.iter().filter(|x| *x == "mousemove").count();
        let moves_plan = p
            .iter()
            .filter(|e| matches!(e, InputEvent::Motion { .. }))
            .count();
        assert_eq!(moves_plan, moves_argv);
        let pauses = p
            .iter()
            .filter(|e| matches!(e, InputEvent::Pause(_)))
            .count();
        assert_eq!(pauses, a.iter().filter(|x| *x == "sleep").count());
    }

    #[test]
    fn chord_plans() {
        let m = sample_us_keymap();
        assert_eq!(
            chord_plan(&m, "ctrl+a").unwrap(),
            [k(37, true), k(38, true), k(38, false), k(37, false)]
        );
        assert_eq!(
            chord_plan(&m, "Return").unwrap(),
            [k(36, true), k(36, false)]
        );
        // Uppercase final key adds Shift_L like xdotool.
        assert_eq!(
            chord_plan(&m, "ctrl+A").unwrap(),
            [
                k(37, true),
                k(50, true),
                k(38, true),
                k(38, false),
                k(50, false),
                k(37, false)
            ]
        );
        assert_eq!(chord_plan(&m, "super+q"), None); // Super_L not on this map
        assert_eq!(chord_plan(&m, "ctrl+"), None);
        assert_eq!(chord_plan(&m, "XF86AudioPlay"), None);
    }
}
