//! Mapping from macbox hardware-button names to WebDriverAgent actions.

use macbox_core::{Error, Result};

/// What a macbox button name turns into on the WDA side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WdaButton {
    /// `POST /session/{sid}/wda/pressButton` with `{"name": <this>}`.
    ///
    /// WDA's iOS button table (`fb_availableButtonNames`,
    /// WebDriverAgentLib/Categories/XCUIDevice+FBHelpers.m:61-86) has `home` always,
    /// `volumeup` / `volumedown` on real devices only, and `action` / `camera` only
    /// where the hardware has them.
    Press(&'static str),
    /// WDA has no power button. A power press is emulated by toggling the lock state:
    /// `GET /wda/locked`, then `POST /wda/unlock` if locked or `POST /wda/lock` otherwise
    /// (FBCustomCommands.m:50-55, all registered without a session).
    PowerToggle,
}

/// Map a macbox button name (`home`, `power`, `volume-up`, `volume-down`, plus WDA's own
/// `action` / `camera`) to the WDA action. Matching is case-insensitive and accepts `_`
/// or no separator in place of `-` (e.g. `volume_up`, `volumeup`).
///
/// Unknown names return [`Error::Unsupported`] without touching the network.
pub fn map_button(name: &str) -> Result<WdaButton> {
    let norm: String = name
        .trim()
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .flat_map(char::to_lowercase)
        .collect();
    match norm.as_str() {
        "home" => Ok(WdaButton::Press("home")),
        "volumeup" => Ok(WdaButton::Press("volumeup")),
        "volumedown" => Ok(WdaButton::Press("volumedown")),
        "action" => Ok(WdaButton::Press("action")),
        "camera" => Ok(WdaButton::Press("camera")),
        "power" | "lock" | "sleep" => Ok(WdaButton::PowerToggle),
        _ => Err(Error::unsupported(
            "wda",
            format!("press_button '{name}' (supported: home, power, volume-up, volume-down, action, camera)"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_macbox_names() {
        assert_eq!(map_button("home").unwrap(), WdaButton::Press("home"));
        assert_eq!(map_button("HOME").unwrap(), WdaButton::Press("home"));
        assert_eq!(
            map_button("volume-up").unwrap(),
            WdaButton::Press("volumeup")
        );
        assert_eq!(
            map_button("volume_down").unwrap(),
            WdaButton::Press("volumedown")
        );
        assert_eq!(
            map_button("VolumeUp").unwrap(),
            WdaButton::Press("volumeup")
        );
        assert_eq!(map_button("power").unwrap(), WdaButton::PowerToggle);
        assert_eq!(map_button("camera").unwrap(), WdaButton::Press("camera"));
    }

    #[test]
    fn rejects_unknown() {
        let err = map_button("siri").unwrap_err();
        assert!(matches!(err, Error::Unsupported { .. }), "{err}");
        assert!(map_button("").is_err());
    }
}
