//! Viewer input events (WebSocket JSON) and their validation / forwarding to the backend.

use macbox_core::{DeviceBackend, Point, Swipe};
use serde::{Deserialize, Serialize};

/// Maximum characters accepted in a `text` event.
pub const MAX_TEXT_CHARS: usize = 4096;
/// Maximum length of a `button` name.
pub const MAX_BUTTON_LEN: usize = 64;
/// Sanity cap on any coordinate, in device points.
pub const MAX_COORD: f64 = 100_000.0;
/// Maximum swipe duration in seconds.
pub const MAX_SWIPE_SECONDS: f64 = 10.0;
/// Swipe duration used when the event omits `duration`.
pub const DEFAULT_SWIPE_SECONDS: f64 = 0.3;

fn default_swipe_duration() -> f64 {
    DEFAULT_SWIPE_SECONDS
}

/// An input event sent by a viewer. Coordinates are device points; `duration` is seconds.
///
/// Wire format (JSON text message): `{"type":"tap","x":..,"y":..}`,
/// `{"type":"swipe","x1":..,"y1":..,"x2":..,"y2":..,"duration":..}` (duration optional, default
/// 0.3 s), `{"type":"text","text":".."}`, `{"type":"button","name":"home"}`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum InputEvent {
    Tap {
        x: f64,
        y: f64,
    },
    Swipe {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        #[serde(default = "default_swipe_duration")]
        duration: f64,
    },
    Text {
        text: String,
    },
    Button {
        name: String,
    },
}

fn check_coord(name: &str, v: f64) -> Result<(), String> {
    if !v.is_finite() {
        return Err(format!("{name} must be a finite number"));
    }
    if v < 0.0 {
        return Err(format!("{name} must be non-negative"));
    }
    if v > MAX_COORD {
        return Err(format!("{name} must be at most {MAX_COORD}"));
    }
    Ok(())
}

impl InputEvent {
    /// Parse and validate one JSON message.
    pub fn parse(json: &str) -> Result<Self, String> {
        let ev: InputEvent =
            serde_json::from_str(json).map_err(|e| format!("invalid input event: {e}"))?;
        ev.validate()?;
        Ok(ev)
    }

    /// Short name of the event kind, for logs and errors.
    pub fn kind(&self) -> &'static str {
        match self {
            InputEvent::Tap { .. } => "tap",
            InputEvent::Swipe { .. } => "swipe",
            InputEvent::Text { .. } => "text",
            InputEvent::Button { .. } => "button",
        }
    }

    /// Check coordinates are finite and non-negative, text is 1..=4096 chars, etc.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            InputEvent::Tap { x, y } => {
                check_coord("x", *x)?;
                check_coord("y", *y)
            }
            InputEvent::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration,
            } => {
                check_coord("x1", *x1)?;
                check_coord("y1", *y1)?;
                check_coord("x2", *x2)?;
                check_coord("y2", *y2)?;
                if !duration.is_finite() || *duration < 0.0 || *duration > MAX_SWIPE_SECONDS {
                    return Err(format!(
                        "duration must be between 0 and {MAX_SWIPE_SECONDS} seconds"
                    ));
                }
                Ok(())
            }
            InputEvent::Text { text } => {
                if text.is_empty() {
                    return Err("text must not be empty".into());
                }
                let n = text.chars().count();
                if n > MAX_TEXT_CHARS {
                    return Err(format!(
                        "text is {n} characters; the limit is {MAX_TEXT_CHARS}"
                    ));
                }
                Ok(())
            }
            InputEvent::Button { name } => {
                if name.is_empty() || name.len() > MAX_BUTTON_LEN {
                    return Err(format!(
                        "button name must be 1..={MAX_BUTTON_LEN} characters"
                    ));
                }
                if !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                {
                    return Err(
                        "button name may contain only ASCII letters, digits, '-' and '_'".into(),
                    );
                }
                Ok(())
            }
        }
    }

    /// Forward the event to the backend. Unknown button names are rejected by the backend.
    pub async fn apply(&self, backend: &dyn DeviceBackend) -> macbox_core::Result<()> {
        match self {
            InputEvent::Tap { x, y } => backend.tap(Point { x: *x, y: *y }).await,
            InputEvent::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration,
            } => {
                backend
                    .swipe(Swipe {
                        from: Point { x: *x1, y: *y1 },
                        to: Point { x: *x2, y: *y2 },
                        duration: *duration,
                    })
                    .await
            }
            InputEvent::Text { text } => backend.type_text(text).await,
            InputEvent::Button { name } => backend.press_button(name).await,
        }
    }
}

/// Reply to one input event: `{"ok":true}` or `{"ok":false,"error":"..."}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputReply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl InputReply {
    pub fn ok() -> Self {
        InputReply {
            ok: true,
            error: None,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        InputReply {
            ok: false,
            error: Some(msg.into()),
        }
    }

    /// Serialize to the JSON wire form.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self)
            .unwrap_or_else(|_| r#"{"ok":false,"error":"reply serialization failed"}"#.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_kinds() {
        assert_eq!(
            InputEvent::parse(r#"{"type":"tap","x":10,"y":20.5}"#).unwrap(),
            InputEvent::Tap { x: 10.0, y: 20.5 }
        );
        assert_eq!(
            InputEvent::parse(r#"{"type":"swipe","x1":1,"y1":2,"x2":3,"y2":4}"#).unwrap(),
            InputEvent::Swipe {
                x1: 1.0,
                y1: 2.0,
                x2: 3.0,
                y2: 4.0,
                duration: DEFAULT_SWIPE_SECONDS
            }
        );
        assert_eq!(
            InputEvent::parse(r#"{"type":"text","text":"hi"}"#).unwrap(),
            InputEvent::Text { text: "hi".into() }
        );
        assert_eq!(
            InputEvent::parse(r#"{"type":"button","name":"volume-up"}"#).unwrap(),
            InputEvent::Button {
                name: "volume-up".into()
            }
        );
    }

    #[test]
    fn rejects_bad_input() {
        for bad in [
            "not json",
            r#"{"type":"pinch"}"#,
            r#"{"type":"tap","x":-1,"y":2}"#,
            r#"{"type":"tap","x":"1","y":2}"#,
            r#"{"type":"tap","x":1e300,"y":2}"#,
            r#"{"type":"swipe","x1":1,"y1":2,"x2":3,"y2":4,"duration":-1}"#,
            r#"{"type":"swipe","x1":1,"y1":2,"x2":3,"y2":4,"duration":99}"#,
            r#"{"type":"text","text":""}"#,
            r#"{"type":"button","name":""}"#,
            r#"{"type":"button","name":"home; rm -rf"}"#,
        ] {
            assert!(InputEvent::parse(bad).is_err(), "accepted {bad}");
        }
        let long = "x".repeat(MAX_TEXT_CHARS + 1);
        let ev = InputEvent::Text { text: long };
        assert!(ev.validate().unwrap_err().contains("4096"));
        assert!(InputEvent::Text {
            text: "é".repeat(MAX_TEXT_CHARS)
        }
        .validate()
        .is_ok());
        assert!(InputEvent::Tap {
            x: f64::NAN,
            y: 0.0
        }
        .validate()
        .is_err());
        assert!(InputEvent::Tap {
            x: f64::INFINITY,
            y: 0.0
        }
        .validate()
        .is_err());
    }

    #[test]
    fn reply_json() {
        assert_eq!(InputReply::ok().to_json(), r#"{"ok":true}"#);
        assert_eq!(
            InputReply::err("nope").to_json(),
            r#"{"ok":false,"error":"nope"}"#
        );
    }
}
