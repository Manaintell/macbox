use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Which Apple platform an artifact targets / a backend runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Ios,
    Macos,
    /// Linux builds of cross-platform apps (e.g. Electron), run and tested inside the sandbox.
    Linux,
}

impl std::fmt::Display for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Platform::Ios => f.write_str("ios"),
            Platform::Macos => f.write_str("macos"),
            Platform::Linux => f.write_str("linux"),
        }
    }
}

impl std::str::FromStr for Platform {
    type Err = crate::Error;
    fn from_str(s: &str) -> crate::Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "ios" | "iphone" | "iphoneos" => Ok(Platform::Ios),
            "macos" | "mac" | "osx" | "darwin" => Ok(Platform::Macos),
            "linux" => Ok(Platform::Linux),
            other => Err(crate::Error::Config(format!(
                "unknown platform '{other}' (expected ios|macos|linux)"
            ))),
        }
    }
}

/// A built (and possibly signed) application bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    /// Path to the `.app` bundle, `.ipa`, or bare Mach-O binary.
    pub path: PathBuf,
    pub platform: Platform,
    /// CFBundleIdentifier, when known.
    pub bundle_id: Option<String>,
    /// Whether a code signature was applied.
    pub signed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn center(&self) -> Point {
        Point {
            x: self.x + self.width / 2.0,
            y: self.y + self.height / 2.0,
        }
    }
}

/// Encoding of a [`Screenshot`]'s bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Png,
    Jpeg,
}

impl ImageFormat {
    pub fn mime(&self) -> &'static str {
        match self {
            ImageFormat::Png => "image/png",
            ImageFormat::Jpeg => "image/jpeg",
        }
    }

    /// Sniff the format from magic bytes.
    pub fn sniff(data: &[u8]) -> Option<Self> {
        if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(ImageFormat::Png)
        } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(ImageFormat::Jpeg)
        } else {
            None
        }
    }
}

/// A screenshot of the device screen. vphoned returns JPEG; WDA / simctl return PNG.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screenshot {
    /// Raw image bytes (consumers that need JSON base64-encode them).
    #[serde(skip)]
    pub data: Vec<u8>,
    pub format: ImageFormat,
    /// Pixel dimensions (0 if they could not be read from the header).
    pub width: u32,
    pub height: u32,
}

impl Screenshot {
    /// Read width/height from a PNG IHDR chunk. Returns None if not a PNG.
    pub fn png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
        const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
        if png.len() < 24 || &png[..8] != SIG || &png[12..16] != b"IHDR" {
            return None;
        }
        let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
        Some((w, h))
    }

    /// Read width/height from the first JPEG SOFn marker. Returns None if not a JPEG.
    pub fn jpeg_dimensions(jpg: &[u8]) -> Option<(u32, u32)> {
        if jpg.len() < 4 || jpg[0] != 0xFF || jpg[1] != 0xD8 {
            return None;
        }
        let mut i = 2;
        while i + 4 <= jpg.len() {
            if jpg[i] != 0xFF {
                return None;
            }
            let marker = jpg[i + 1];
            // Fill bytes / standalone markers without a length.
            if marker == 0xFF {
                i += 1;
                continue;
            }
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                i += 2;
                continue;
            }
            let len = u16::from_be_bytes([jpg[i + 2], jpg[i + 3]]) as usize;
            let is_sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
            if is_sof {
                if i + 9 > jpg.len() {
                    return None;
                }
                let h = u16::from_be_bytes([jpg[i + 5], jpg[i + 6]]) as u32;
                let w = u16::from_be_bytes([jpg[i + 7], jpg[i + 8]]) as u32;
                return Some((w, h));
            }
            if len < 2 {
                return None;
            }
            i += 2 + len;
        }
        None
    }

    /// Build from raw bytes, sniffing the format. Unknown formats are treated as PNG with 0x0 size.
    pub fn from_bytes(data: Vec<u8>) -> Self {
        let format = ImageFormat::sniff(&data).unwrap_or(ImageFormat::Png);
        let dims = match format {
            ImageFormat::Png => Self::png_dimensions(&data),
            ImageFormat::Jpeg => Self::jpeg_dimensions(&data),
        };
        let (width, height) = dims.unwrap_or((0, 0));
        Screenshot {
            data,
            format,
            width,
            height,
        }
    }
}

/// One element of the accessibility / UI hierarchy, normalized across backends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct UiNode {
    /// Element type, e.g. "Button", "StaticText", "TextField".
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub frame: Rect,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<UiNode>,
}

fn default_true() -> bool {
    true
}

impl UiNode {
    /// Depth-first search for the first node whose label, identifier or value equals `text`.
    pub fn find(&self, text: &str) -> Option<&UiNode> {
        let hit = |o: &Option<String>| o.as_deref() == Some(text);
        if hit(&self.label) || hit(&self.identifier) || hit(&self.value) {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(text))
    }

    /// Total number of nodes in this subtree.
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(UiNode::count).sum::<usize>()
    }
}

/// A single log line from the device / app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    /// Severity as reported by the source (e.g. "Default", "Error"), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    pub message: String,
}

/// What logs to fetch. vphoned blocks for `seconds` (0.1–60) collecting syslog;
/// snapshot-style backends (simctl `log show`) look back `seconds` instead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogQuery {
    /// Only lines from this process name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    /// Collection / look-back window in seconds. Backends clamp to their limits.
    #[serde(default = "default_log_seconds")]
    pub seconds: f64,
    /// Maximum number of lines to return (newest last).
    #[serde(default = "default_log_limit")]
    pub limit: usize,
}

fn default_log_seconds() -> f64 {
    5.0
}
fn default_log_limit() -> usize {
    500
}

impl Default for LogQuery {
    fn default() -> Self {
        LogQuery {
            process: None,
            seconds: default_log_seconds(),
            limit: default_log_limit(),
        }
    }
}

/// Swipe / drag gesture.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Swipe {
    pub from: Point,
    pub to: Point,
    /// Duration in seconds.
    pub duration: f64,
}

/// Status reported by `DeviceBackend::status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendStatus {
    pub backend: String,
    pub platform: Platform,
    pub ready: bool,
    pub detail: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_roundtrip() {
        assert_eq!("iOS".parse::<Platform>().unwrap(), Platform::Ios);
        assert_eq!("mac".parse::<Platform>().unwrap(), Platform::Macos);
        assert!("android".parse::<Platform>().is_err());
        assert_eq!(Platform::Ios.to_string(), "ios");
    }

    #[test]
    fn png_dims() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&390u32.to_be_bytes());
        png.extend_from_slice(&844u32.to_be_bytes());
        let s = Screenshot::from_bytes(png);
        assert_eq!(s.format, ImageFormat::Png);
        assert_eq!((s.width, s.height), (390, 844));
        assert_eq!(Screenshot::png_dimensions(b"nope"), None);
    }

    #[test]
    fn jpeg_dims() {
        // SOI, APP0 (len 16), SOF0 (len 17) with height 2796, width 1290.
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        j.extend_from_slice(&[0u8; 14]);
        j.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        j.extend_from_slice(&2796u16.to_be_bytes());
        j.extend_from_slice(&1290u16.to_be_bytes());
        j.extend_from_slice(&[0u8; 10]);
        let s = Screenshot::from_bytes(j);
        assert_eq!(s.format, ImageFormat::Jpeg);
        assert_eq!((s.width, s.height), (1290, 2796));
        assert_eq!(ImageFormat::Jpeg.mime(), "image/jpeg");
        assert_eq!(Screenshot::jpeg_dimensions(&[0xFF, 0xD8, 0x00]), None);
    }

    #[test]
    fn ui_find() {
        let tree = UiNode {
            role: "Window".into(),
            children: vec![UiNode {
                role: "Button".into(),
                label: Some("Login".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(tree.find("Login").unwrap().role, "Button");
        assert_eq!(tree.count(), 2);
        assert!(tree.find("Nope").is_none());
    }
}
