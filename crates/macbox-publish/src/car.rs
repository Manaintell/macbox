//! Clean-room writer (and reader) for compiled asset catalogs (`Assets.car`),
//! scoped to the one asset an App Store build must have: the iOS **AppIcon**.
//!
//! Since the iOS 11 SDK, App Store Connect requires app icons to live in an
//! asset catalog, with `CFBundleIconName` naming the icon set
//! (<https://developer.apple.com/forums/thread/92638>,
//! <https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleiconname>).
//! Xcode's `actool` produces that catalog, and it is macOS-only. This module
//! writes the same structure from Linux.
//!
//! # Provenance of the format
//!
//! Every field below was copied from Apple-built catalogs on a macOS 26.7 host,
//! read **in place** and never copied into the repository. They were parsed
//! with an independent reader and cross-checked with `/usr/bin/assetutil --info`.
//! The primary template is
//! `/System/Library/ExtensionKit/Extensions/EventKitUIRemoteUIExtension.appex/Contents/Resources/Assets.car`,
//! an iOS-family (`macosx-ios`, Xcode 26.3, CoreUI 975) catalog that holds
//! nothing but an `AppIcon`. It is cross-checked against `Screen Time.app` and
//! `Batteries.app` in `/System/Library/CoreServices`. The research write-up with
//! citations is `docs/research/publish-car-format.md`; section numbers below
//! (§n) refer to it. The facts it relies on most:
//!
//! * **BOM container** (§2): a big-endian `BOMStore` header. Block data starts at
//!   offset 512, each block is 16-byte aligned and blocks sit in ID order. The
//!   vars table and then the block index come at the end. The index has 256
//!   slots followed by a 20-byte zero tail. The header block count is the
//!   highest block ID in use.
//! * **BOM trees** (§2.2, §2.3): a 29-byte `tree` header whose big-endian key
//!   length field is the fixed key length, or `0xFFFFFFFF` when keys differ. In
//!   a fixed-length tree the leaf is `entries, u32 0, a copy of every key in
//!   entry order` and its length is `blockSize + Σ keyLen`. A third party
//!   reported this exact detail as the cause of App Store Connect builds that
//!   stay in `PROCESSING` forever (AssetKit PR #3/#6). It was confirmed in all
//!   200 single-leaf RENDITIONS trees under `/System`. Entries are sorted by raw
//!   key bytes (200/200 RENDITIONS and FACETKEYS trees).
//! * **Block allocation order** (§2.3): key block before value block, in this
//!   order: CARHEADER, RENDITIONS tree and leaf, FACETKEYS tree and leaf,
//!   APPEARANCEKEYS tree and leaf, appearance key and value, facet key and value,
//!   KEYFORMAT, rendition key and value pairs, EXTENDED_METADATA, BITMAPKEYS tree,
//!   its leaf and its values.
//! * **KEYFORMAT** (§3.3): per catalog. The template's list is
//!   `[scale, idiom, subtype, dimension2, identifier, element, part, state]`.
//!   That is [`KEY_FORMAT`].
//! * **FACETKEYS / BITMAPKEYS** (§3.4, §3.6): `AppIcon` uses NameIdentifier 6849
//!   in every Apple catalog examined. The name hash is not known, so only
//!   `AppIcon` is supported unless the caller supplies an identifier. A
//!   BITMAPKEYS value is a per-attribute bitmask of the values the facet's
//!   renditions take. Identifier, element and part are `0xFFFFFFFF`.
//! * **Renditions** (§3.7): a 184-byte `ISTC` CSI header and TLVs
//!   1001/1003/1004/1006/1007. The bitmap is layout 12, `BGRA` pixels, rows
//!   padded to 32 bytes, in an `MLEC` body (`1, 4 = lzfse, chunkCount`). Chunks
//!   are `h/3` rows each plus a remainder chunk, so 1024 rows split as
//!   341/341/341/1. The size index is part 218, layout 1010, with a `SISM` body.
//!
//! # What is not verified
//!
//! The following are design choices, each switchable through [`CarOptions`]:
//!
//! * **Shape for a single 1024 px icon.** [`IconLayout::PerIdiomMaster`] (the
//!   default) stores the master once for iPhone and once for iPad, with one
//!   `SISM` record each. That is the shape a third party reports for actool 26.6
//!   on iOS, and the one their builds reached `VALID` with (AssetKit PR #3). It
//!   has not been reproduced here, because this host has no `actool` and no
//!   iphoneos catalog. [`IconLayout::Universal`] mirrors the observed
//!   `Batteries.app` (Catalyst) shape instead.
//! * **EXTENDED_METADATA.** We write platform `ios` (observed in some /System
//!   catalogs) with the deployment target as the platform version. What actool
//!   writes for `iphoneos` is unverified. Slot 0 (a thinning-parameters string in
//!   thinned /System catalogs) is left empty.
//! * **Partial Info.plist and loose PNGs.** We follow the third-party report of
//!   actool 26.5 output: `AppIcon60x60@2x.png` and `AppIcon76x76@2x~ipad.png`,
//!   `CFBundleIcons{,~ipad}` (fork `docs/coreui-970-format.md`:248), plus a
//!   top-level `CFBundleIconName`.
//! * **Acceptance by App Store Connect.** This writer passing `assetutil` does not
//!   prove it (§0). The integration tests add a structural comparison against an
//!   Apple-built catalog. Only a real upload reaching `VALID` closes the gap.
//!
//! Tool strings are honest: the header names macbox-publish, not Xcode (§3.1;
//! spoofing them did not change App Store outcomes per AssetKit PR #3).

use std::f64::consts::PI;

use macbox_core::{Error, Result};

use crate::plist::{Dict, PlistValue};

// ---------------------------------------------------------------------------
// Public constants
// ---------------------------------------------------------------------------

/// CoreUI rendition attribute IDs (§3.3; timac 2018 and xcbuild
/// `car_format.h`:96-122, confirmed by `assetutil`'s "Key Format" names).
pub mod attr {
    pub const ELEMENT: u32 = 1;
    pub const PART: u32 = 2;
    pub const APPEARANCE: u32 = 7;
    pub const DIMENSION1: u32 = 8;
    /// assetutil "Icon Index".
    pub const DIMENSION2: u32 = 9;
    pub const STATE: u32 = 10;
    pub const SCALE: u32 = 12;
    pub const IDIOM: u32 = 15;
    pub const SUBTYPE: u32 = 16;
    /// The facet's NameIdentifier.
    pub const IDENTIFIER: u32 = 17;
}

/// Idiom values (§3.3; xcbuild `car_format.h`:172-180, assetutil confirms 2 = pad
/// and 6 = marketing).
pub mod idiom {
    pub const UNIVERSAL: u16 = 0;
    pub const PHONE: u16 = 1;
    pub const PAD: u16 = 2;
    pub const MARKETING: u16 = 6;
}

/// KEYFORMAT token list, copied from the AppIcon-only iOS-family Apple catalog
/// (EventKitUIRemoteUIExtension.appex; `assetutil` "Key Format": Scale, Idiom,
/// Subtype, Dimension2, Identifier, Element, Part, State). Rendition keys and
/// BITMAPKEYS masks are derived from this list.
pub const KEY_FORMAT: [u32; 8] = [
    attr::SCALE,
    attr::IDIOM,
    attr::SUBTYPE,
    attr::DIMENSION2,
    attr::IDENTIFIER,
    attr::ELEMENT,
    attr::PART,
    attr::STATE,
];

/// NameIdentifier for the facet `AppIcon`: 6849 in every Apple catalog examined
/// (§3.4). The general name hash is unknown.
pub const APP_ICON_NAME_IDENTIFIER: u16 = 6849;

/// Element value of every app-icon facet and rendition (§3.4, FACETKEYS `1=85`).
pub const ELEMENT_ICON: u16 = 85;
/// Part of icon bitmaps (§5.1).
pub const PART_ICON_IMAGE: u16 = 220;
/// Part of the multisize index ("SISM") records (§3.7).
pub const PART_MULTISIZE_INDEX: u16 = 218;

/// CSI layout of a standalone one-part bitmap (§3.7).
pub const LAYOUT_BITMAP: u16 = 12;
/// CSI layout of a multisize-image index (§3.7).
pub const LAYOUT_MULTISIZE_INDEX: u16 = 1010;

/// MLEC compression code for LZFSE (§3.7: assetutil "Compression: lzfse").
pub const COMPRESSION_LZFSE: u32 = 4;

/// Pixel size of the App Store master icon.
pub const MASTER_ICON_PIXELS: u32 = 1024;

const COREUI_VERSION: u32 = 975;
const STORAGE_VERSION: u32 = 17;
const SCHEMA_VERSION: u32 = 2;
const COLOR_SPACE_ID: u32 = 1;
/// keySemantics 2 in app catalogs holding an AppIcon (§3.1).
const KEY_SEMANTICS: u32 = 2;
const CARHEADER_LEN: usize = 436;
const EXTENDED_METADATA_LEN: usize = 1028;
const CSI_HEADER_LEN: usize = 184;
const TREE_BLOCK_SIZE: u32 = 4096;
const BITMAPKEYS_BLOCK_SIZE: u32 = 1024;
const BOM_FIRST_BLOCK: usize = 512;
const BOM_ALIGN: usize = 16;
const BOM_INDEX_SLOTS: usize = 256;
const BOM_INDEX_TAIL: usize = 20;
const ROW_ALIGN: usize = 32;
const APPEARANCE_ANY: &str = "UIAppearanceAny";

// ---------------------------------------------------------------------------
// Public API types
// ---------------------------------------------------------------------------

/// The icon artwork: a 1024×1024 PNG (the Xcode 14+ "single size" icon, and
/// the App Store icon). It must be fully opaque, because the App Store rejects
/// icons with transparency (ITMS-90717; the code comes from search snippets, §5
/// of `publish-xcode-stamps.md`).
#[derive(Debug, Clone)]
pub struct IconSource {
    pub png_1024: Vec<u8>,
}

/// Target platform. Only iOS is supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Platform {
    #[default]
    Ios,
}

/// How the single 1024 px master is stored in the catalog (see module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconLayout {
    /// The master stored for iPhone and for iPad (icon index 1), with one SISM
    /// record each. This is the actool 26.6 iOS shape as reported by a third
    /// party, who also reported `VALID` builds with it. Unverified here.
    #[default]
    PerIdiomMaster,
    /// The master stored once as idiom universal, as in the observed Catalyst
    /// `Batteries.app` catalog.
    Universal,
}

/// Options for [`build_app_icon_car`].
#[derive(Debug, Clone)]
pub struct CarOptions {
    pub platform: Platform,
    /// `MinimumOSVersion`, e.g. `"17.0"`. Written as the catalog's platform
    /// version in EXTENDED_METADATA.
    pub deployment_target: String,
    /// Icon set name; `"AppIcon"` is the Xcode default.
    pub icon_name: String,
    /// NameIdentifier for `icon_name`. `None` means 6849, which is accepted only
    /// for `"AppIcon"`, because the hash actool uses for other names is unknown.
    pub name_identifier: Option<u16>,
    pub layout: IconLayout,
    /// Also emit the loose `AppIcon60x60@2x.png` / `AppIcon76x76@2x~ipad.png`
    /// files and list them in `CFBundleIcons{,~ipad}` (actool's shape, per the
    /// third-party report).
    pub loose_icons: bool,
    /// CARHEADER `mainVersionString` (honest default: names macbox-publish).
    pub main_version: String,
    /// CARHEADER `versionString`; assetutil shows it as "AssetStorageVersion".
    pub version_string: String,
    /// EXTENDED_METADATA "Authoring Tool".
    pub authoring_tool: String,
}

impl Default for CarOptions {
    fn default() -> Self {
        Self::ios("17.0")
    }
}

impl CarOptions {
    /// iOS `AppIcon` options with the default (honest) tool strings.
    pub fn ios(deployment_target: impl Into<String>) -> Self {
        let v = env!("CARGO_PKG_VERSION");
        CarOptions {
            platform: Platform::Ios,
            deployment_target: deployment_target.into(),
            icon_name: "AppIcon".to_string(),
            name_identifier: None,
            layout: IconLayout::default(),
            loose_icons: true,
            main_version: format!("@(#)PROGRAM:macbox-publish  PROJECT:macbox-publish-{v}"),
            version_string: format!("macbox-publish {v} (CoreUI 975 storage 17 layout)"),
            authoring_tool: format!(
                "@(#)PROGRAM:macbox-publish  PROJECT:macbox-publish-{v} car writer"
            ),
        }
    }
}

/// Output of [`build_app_icon_car`].
#[derive(Debug, Clone)]
pub struct CarOutput {
    /// Bytes of `Assets.car`, to be placed at the app bundle root.
    pub car_bytes: Vec<u8>,
    /// Info.plist keys to merge (top-level): `CFBundleIconName`, `CFBundleIcons`,
    /// `CFBundleIcons~ipad`.
    pub info_plist_additions: Vec<(String, PlistValue)>,
    /// Bundle-relative files to write next to `Assets.car` (loose icons).
    pub extra_files: Vec<(String, Vec<u8>)>,
}

/// Summary produced by [`parse_car`]. It holds enough to check a catalog
/// structurally against an Apple-built one.
#[derive(Debug, Clone, Default)]
pub struct CarSummary {
    /// BOM vars in file order.
    pub vars: Vec<String>,
    /// BOM header block count.
    pub block_count: u32,
    /// Number of slots in the BOM block index.
    pub index_slots: u32,
    /// Byte length of the BOM index; Apple writes `4 + 8·slots + 20`.
    pub index_len: u32,
    /// Whether every non-empty block starts on a 16-byte boundary at or after 512.
    pub blocks_aligned: bool,
    /// Whether block addresses increase with block ID.
    pub blocks_in_id_order: bool,
    pub header: CarHeaderSummary,
    pub key_format: Vec<u32>,
    pub platform: String,
    pub platform_version: String,
    pub authoring_tool: String,
    pub thinning_parameters: String,
    pub trees: Vec<TreeSummary>,
    pub facets: Vec<FacetSummary>,
    pub appearances: Vec<(String, u16)>,
    /// BITMAPKEYS: (NameIdentifier, raw value as u32 LE words).
    pub bitmap_keys: Vec<(u32, Vec<u32>)>,
    pub renditions: Vec<RenditionSummary>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CarHeaderSummary {
    pub coreui_version: u32,
    pub storage_version: u32,
    pub storage_timestamp: u32,
    pub rendition_count: u32,
    pub main_version: String,
    pub version_string: String,
    pub uuid: [u8; 16],
    pub associated_checksum: u32,
    pub schema_version: u32,
    pub color_space_id: u32,
    pub key_semantics: u32,
}

/// One BOM tree, as laid out on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeSummary {
    pub name: String,
    pub block_size: u32,
    pub path_count: u32,
    pub path_internal: bool,
    /// The big-endian key-length field (0xFFFFFFFF = variable).
    pub key_len_field: u32,
    /// Number of leaf nodes walked.
    pub leaves: u32,
    /// Lengths of the leaf blocks.
    pub leaf_lens: Vec<u32>,
    /// True when every leaf carries `u32 0` plus a copy of its keys after the
    /// entries (the layout App Store processing depends on, §2.3).
    pub key_copy_present: bool,
    /// Whether keys are in ascending raw-byte order (inline keys: numeric order).
    pub keys_sorted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetSummary {
    pub name: String,
    pub hotspot: (u16, u16),
    /// (attribute, value) pairs.
    pub attributes: Vec<(u16, u16)>,
}

impl FacetSummary {
    pub fn identifier(&self) -> Option<u16> {
        self.attributes
            .iter()
            .find(|(a, _)| u32::from(*a) == attr::IDENTIFIER)
            .map(|(_, v)| *v)
    }
}

#[derive(Debug, Clone)]
pub struct RenditionSummary {
    /// (attribute ID, value) in KEYFORMAT order.
    pub key: Vec<(u32, u16)>,
    pub name: String,
    pub flags: u32,
    pub width: u32,
    pub height: u32,
    /// Scale × 100 (100 = @1x).
    pub scale_x100: u32,
    /// Pixel format as stored on disk (`b"BGRA"` for ARGB8).
    pub pixel_format: [u8; 4],
    pub color_space: u32,
    pub layout: u16,
    /// TLV entries: (type, raw bytes).
    pub tlvs: Vec<(u32, Vec<u8>)>,
    pub body: RenditionBody,
}

impl RenditionSummary {
    /// Value of attribute `id` in this rendition's key, if present.
    pub fn attr(&self, id: u32) -> Option<u16> {
        self.key.iter().find(|(a, _)| *a == id).map(|(_, v)| *v)
    }
}

#[derive(Debug, Clone)]
pub enum RenditionBody {
    /// `MLEC` bitmap. `pixels` holds the decompressed rows (`bytes_per_row × height`).
    Bitmap {
        /// The u32 after `MLEC` (1 in every Apple icon bitmap, §3.7).
        alpha_word: u32,
        compression: u32,
        bytes_per_row: u32,
        /// Rows per KCBC chunk.
        chunk_rows: Vec<u32>,
        pixels: Vec<u8>,
    },
    /// `SISM` multisize index: (width pt, height pt, icon index).
    MultisizeIndex(Vec<(u32, u32, u32)>),
    /// Anything else (packed atlases, links, colors, ...): raw body bytes.
    Other(Vec<u8>),
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

/// Build `Assets.car` (plus the Info.plist additions and loose icon files) for
/// an iOS app icon from a single opaque 1024×1024 PNG.
pub fn build_app_icon_car(src: &IconSource, opts: &CarOptions) -> Result<CarOutput> {
    let Platform::Ios = opts.platform;
    validate_deployment_target(&opts.deployment_target)?;
    let identifier = resolve_identifier(opts)?;
    check_c_string(&opts.icon_name, 128, "icon_name")?;
    check_c_string(&opts.main_version, 128, "main_version")?;
    check_c_string(&opts.version_string, 256, "version_string")?;
    check_c_string(&opts.authoring_tool, 252, "authoring_tool")?;
    check_c_string(&opts.deployment_target, 252, "deployment_target")?;

    let img = decode_png_rgba(&src.png_1024)?;
    if img.width != MASTER_ICON_PIXELS || img.height != MASTER_ICON_PIXELS {
        return Err(car_err(format!(
            "app icon must be {MASTER_ICON_PIXELS}x{MASTER_ICON_PIXELS} pixels, got {}x{}",
            img.width, img.height
        )));
    }
    if let Some(i) = img.rgba.as_chunks::<4>().0.iter().position(|p| p[3] != 255) {
        let w = img.width as usize;
        return Err(car_err(format!(
            "app icon has transparent pixels (first at x={}, y={}); the App Store rejects icons with \
             transparency (ITMS-90717). Flatten it onto an opaque background",
            i % w,
            i / w
        )));
    }

    // One compressed body, shared by every idiom that stores the master.
    let bitmap_name = format!(
        "{}{}x{}.png",
        opts.icon_name, MASTER_ICON_PIXELS, MASTER_ICON_PIXELS
    );
    let bitmap_csi = bitmap_csi(&bitmap_name, img.width, img.height, 100, &img.rgba)?;

    let idioms: &[u16] = match opts.layout {
        IconLayout::PerIdiomMaster => &[idiom::PHONE, idiom::PAD],
        IconLayout::Universal => &[idiom::UNIVERSAL],
    };
    let mut renditions = Vec::new();
    for &idm in idioms {
        // Multisize index: one record, the 1024 pt master at icon index 1.
        renditions.push(Rendition {
            key: rendition_key(&[
                (attr::SCALE, 1),
                (attr::IDIOM, idm),
                (attr::DIMENSION2, 0),
                (attr::IDENTIFIER, identifier),
                (attr::ELEMENT, ELEMENT_ICON),
                (attr::PART, PART_MULTISIZE_INDEX),
            ]),
            csi: sism_csi(
                &opts.icon_name,
                &[(MASTER_ICON_PIXELS, MASTER_ICON_PIXELS, 1)],
            ),
        });
        renditions.push(Rendition {
            key: rendition_key(&[
                (attr::SCALE, 1),
                (attr::IDIOM, idm),
                (attr::DIMENSION2, 1),
                (attr::IDENTIFIER, identifier),
                (attr::ELEMENT, ELEMENT_ICON),
                (attr::PART, PART_ICON_IMAGE),
            ]),
            csi: bitmap_csi.clone(),
        });
    }

    let facet_value = facet_value(&[
        (attr::ELEMENT as u16, ELEMENT_ICON),
        (attr::PART as u16, PART_ICON_IMAGE),
        (attr::IDENTIFIER as u16, identifier),
    ]);

    let catalog = Catalog {
        facets: vec![(opts.icon_name.as_bytes().to_vec(), facet_value)],
        appearances: vec![(APPEARANCE_ANY.as_bytes().to_vec(), 0)],
        renditions,
        identifiers: vec![identifier],
        main_version: opts.main_version.clone(),
        version_string: opts.version_string.clone(),
        platform: "ios".to_string(),
        platform_version: opts.deployment_target.clone(),
        authoring_tool: opts.authoring_tool.clone(),
    };
    let car_bytes = catalog.write()?;

    let mut extra_files = Vec::new();
    if opts.loose_icons {
        let rgb: Vec<u8> = img
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        for (file, px) in loose_icon_files(&opts.icon_name) {
            let small = resize_rgb_lanczos3(&rgb, img.width as usize, img.height as usize, px, px);
            extra_files.push((file, encode_png_rgb(&small, px as u32, px as u32)?));
        }
    }

    Ok(CarOutput {
        car_bytes,
        info_plist_additions: info_plist_additions(&opts.icon_name, opts.loose_icons),
        extra_files,
    })
}

/// Loose icon files actool reportedly writes for an iPhone + iPad AppIcon, as
/// (bundle-relative name, pixel size): 60 pt @2x for iPhone and 76 pt @2x for
/// iPad (third party, AssetKit fork `docs/coreui-970-format.md`:248).
fn loose_icon_files(name: &str) -> Vec<(String, usize)> {
    vec![
        (format!("{name}60x60@2x.png"), 120),
        (format!("{name}76x76@2x~ipad.png"), 152),
    ]
}

fn info_plist_additions(name: &str, loose: bool) -> Vec<(String, PlistValue)> {
    let primary = |files: &[&str]| -> PlistValue {
        let mut d = Dict::new();
        if loose {
            let list: Vec<PlistValue> = files
                .iter()
                .map(|f| PlistValue::from(format!("{name}{f}")))
                .collect();
            d.insert("CFBundleIconFiles", PlistValue::Array(list));
        }
        d.insert("CFBundleIconName", name);
        let mut icons = Dict::new();
        icons.insert("CFBundlePrimaryIcon", PlistValue::Dict(d));
        PlistValue::Dict(icons)
    };
    vec![
        ("CFBundleIconName".to_string(), PlistValue::from(name)),
        ("CFBundleIcons".to_string(), primary(&["60x60"])),
        (
            "CFBundleIcons~ipad".to_string(),
            primary(&["60x60", "76x76"]),
        ),
    ]
}

fn resolve_identifier(opts: &CarOptions) -> Result<u16> {
    match (opts.name_identifier, opts.icon_name.as_str()) {
        (Some(id), _) => Ok(id),
        (None, "AppIcon") => Ok(APP_ICON_NAME_IDENTIFIER),
        (None, other) => Err(car_err(format!(
            "icon set name '{other}' is not supported: actool's NameIdentifier hash is only known for \
             'AppIcon' (6849). Rename the icon set to AppIcon or set CarOptions::name_identifier"
        ))),
    }
}

fn validate_deployment_target(v: &str) -> Result<()> {
    let parts: Vec<&str> = v.split('.').collect();
    let ok = (1..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit()));
    if ok {
        Ok(())
    } else {
        Err(car_err(format!(
            "deployment_target '{v}' is not a version like 17.0"
        )))
    }
}

fn check_c_string(s: &str, cap: usize, what: &str) -> Result<()> {
    if s.len() >= cap || s.as_bytes().contains(&0) {
        return Err(car_err(format!(
            "{what} must be under {cap} bytes and contain no NUL"
        )));
    }
    Ok(())
}

fn car_err(msg: impl std::fmt::Display) -> Error {
    Error::Config(format!("car: {msg}"))
}

/// Pack (attribute, value) pairs into a rendition key in [`KEY_FORMAT`] order.
/// Attributes not given are 0.
fn rendition_key(pairs: &[(u32, u16)]) -> Vec<u16> {
    KEY_FORMAT
        .iter()
        .map(|a| {
            pairs
                .iter()
                .find(|(id, _)| id == a)
                .map(|(_, v)| *v)
                .unwrap_or(0)
        })
        .collect()
}

fn facet_value(attrs: &[(u16, u16)]) -> Vec<u8> {
    let mut v = Vec::new();
    put_u16(&mut v, 0); // hotspot x
    put_u16(&mut v, 0); // hotspot y
    put_u16(&mut v, attrs.len() as u16);
    for (a, val) in attrs {
        put_u16(&mut v, *a);
        put_u16(&mut v, *val);
    }
    v
}

struct Rendition {
    key: Vec<u16>,
    csi: Vec<u8>,
}

impl Rendition {
    fn key_bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.key.len() * 2);
        for t in &self.key {
            put_u16(&mut v, *t);
        }
        v
    }
    fn attr(&self, id: u32) -> u16 {
        KEY_FORMAT
            .iter()
            .position(|a| *a == id)
            .map(|i| self.key[i])
            .unwrap_or(0)
    }
}

/// CSI header (§3.7): 184 bytes, little-endian.
#[allow(clippy::too_many_arguments)]
fn csi_header(
    flags: u32,
    width: u32,
    height: u32,
    scale_x100: u32,
    pixel_format: &[u8; 4],
    color_space: u32,
    layout: u16,
    name: &str,
    tlv_len: u32,
    body_len: u32,
) -> Vec<u8> {
    let mut v = Vec::with_capacity(CSI_HEADER_LEN);
    v.extend_from_slice(b"ISTC");
    put_u32(&mut v, 1); // version
    put_u32(&mut v, flags);
    put_u32(&mut v, width);
    put_u32(&mut v, height);
    put_u32(&mut v, scale_x100);
    v.extend_from_slice(pixel_format);
    put_u32(&mut v, color_space);
    put_u32(&mut v, 0); // modtime
    put_u16(&mut v, layout);
    put_u16(&mut v, 0);
    put_fixed_str(&mut v, name, 128);
    put_u32(&mut v, tlv_len);
    put_u32(&mut v, 1); // bitmapCount
    put_u32(&mut v, 0);
    put_u32(&mut v, body_len);
    debug_assert_eq!(v.len(), CSI_HEADER_LEN);
    v
}

fn tlv(out: &mut Vec<u8>, ty: u32, words: &[u32]) {
    put_u32(out, ty);
    put_u32(out, (words.len() * 4) as u32);
    for w in words {
        put_u32(out, *w);
    }
}

/// Bytes per row for a BGRA bitmap: `4·w` rounded up to 32 (§3.7, true of all
/// 5189 layout-12 BGRA renditions under /System).
fn bytes_per_row(width: u32) -> usize {
    (width as usize * 4).div_ceil(ROW_ALIGN) * ROW_ALIGN
}

/// A layout-12 icon bitmap CSI with TLVs 1001, 1003, 1004, 1006, 1007 in
/// Apple's order and an MLEC/LZFSE body.
fn bitmap_csi(
    name: &str,
    width: u32,
    height: u32,
    scale_x100: u32,
    rgba: &[u8],
) -> Result<Vec<u8>> {
    let bpr = bytes_per_row(width);
    // Opaque input, so premultiplied and straight alpha coincide.
    let mut bgra = vec![0u8; bpr * height as usize];
    for (y, row) in rgba.chunks_exact(width as usize * 4).enumerate() {
        let dst = &mut bgra[y * bpr..y * bpr + width as usize * 4];
        for (d, s) in dst
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(row.as_chunks::<4>().0)
        {
            d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
        }
    }
    let body = mlec_body(&bgra, bpr, height as usize)?;

    let mut tlvs = Vec::new();
    tlv(&mut tlvs, 1001, &[1, 0, 0, width, height]);
    tlv(&mut tlvs, 1003, &[1, 0, 0, 0, 0, width, height]);
    tlv(&mut tlvs, 1004, &[0, 1.0f32.to_bits()]);
    tlv(&mut tlvs, 1006, &[1]);
    tlv(&mut tlvs, 1007, &[bpr as u32]);

    let mut v = csi_header(
        0,
        width,
        height,
        scale_x100,
        b"BGRA",
        1,
        LAYOUT_BITMAP,
        name,
        tlvs.len() as u32,
        body.len() as u32,
    );
    v.extend_from_slice(&tlvs);
    v.extend_from_slice(&body);
    Ok(v)
}

/// `MLEC` body: `'MLEC', u32 1, u32 4 (lzfse), u32 chunkCount`, then per chunk
/// `'KCBC', 8 zero bytes, u32 rows, u32 len, LZFSE stream`. Chunks are `h/3`
/// rows plus a remainder (observed: 1024 → 341/341/341/1, 512 → 170×3/2,
/// 132 → 44×3).
fn mlec_body(pixels: &[u8], bpr: usize, height: usize) -> Result<Vec<u8>> {
    let per = if height >= 3 {
        height / 3
    } else {
        height.max(1)
    };
    let mut chunks = Vec::new();
    let mut y = 0;
    while y < height {
        let rows = per.min(height - y);
        let mut enc = Vec::new();
        lzfse_rust::encode_bytes(&pixels[y * bpr..(y + rows) * bpr], &mut enc)
            .map_err(|e| car_err(format!("lzfse encode: {e}")))?;
        chunks.push((rows, enc));
        y += rows;
    }
    let mut v = Vec::new();
    v.extend_from_slice(b"MLEC");
    put_u32(&mut v, 1);
    put_u32(&mut v, COMPRESSION_LZFSE);
    put_u32(&mut v, chunks.len() as u32);
    for (rows, data) in chunks {
        v.extend_from_slice(b"KCBC");
        v.extend_from_slice(&[0u8; 8]);
        put_u32(&mut v, rows as u32);
        put_u32(&mut v, data.len() as u32);
        v.extend_from_slice(&data);
    }
    Ok(v)
}

/// Part-218 multisize index CSI (layout 1010, TLVs 1004 = (0,0) and 1006 = 1,
/// body `'SISM', u32 1, u32 n, n × {w, h, index}`).
fn sism_csi(name: &str, entries: &[(u32, u32, u32)]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(b"SISM");
    put_u32(&mut body, 1);
    put_u32(&mut body, entries.len() as u32);
    for (w, h, i) in entries {
        put_u32(&mut body, *w);
        put_u32(&mut body, *h);
        put_u32(&mut body, *i);
    }
    let mut tlvs = Vec::new();
    tlv(&mut tlvs, 1004, &[0, 0]);
    tlv(&mut tlvs, 1006, &[1]);
    let mut v = csi_header(
        0,
        0,
        0,
        0,
        &[0; 4],
        0,
        LAYOUT_MULTISIZE_INDEX,
        name,
        tlvs.len() as u32,
        body.len() as u32,
    );
    v.extend_from_slice(&tlvs);
    v.extend_from_slice(&body);
    v
}

/// Everything that goes into one catalog.
struct Catalog {
    /// (name bytes, FACETKEYS value).
    facets: Vec<(Vec<u8>, Vec<u8>)>,
    /// (name bytes, appearance ID).
    appearances: Vec<(Vec<u8>, u16)>,
    renditions: Vec<Rendition>,
    identifiers: Vec<u16>,
    main_version: String,
    version_string: String,
    platform: String,
    platform_version: String,
    authoring_tool: String,
}

impl Catalog {
    fn write(mut self) -> Result<Vec<u8>> {
        self.facets.sort_by(|a, b| a.0.cmp(&b.0));
        self.appearances.sort_by(|a, b| a.0.cmp(&b.0));
        self.renditions.sort_by_key(|a| a.key_bytes());
        self.identifiers.sort_unstable();
        self.identifiers.dedup();
        if self.renditions.windows(2).any(|w| w[0].key == w[1].key) {
            return Err(car_err("duplicate rendition key"));
        }

        let mut bom = BomBuilder::default();
        let carheader = bom.alloc();
        let rend_tree = bom.alloc();
        let rend_leaf = bom.alloc();
        let facet_tree = bom.alloc();
        let facet_leaf = bom.alloc();
        let app_tree = bom.alloc();
        let app_leaf = bom.alloc();

        let mut app_entries = Vec::new();
        for (name, id) in &self.appearances {
            let k = bom.push(name.clone());
            let v = bom.push(id.to_le_bytes().to_vec());
            app_entries.push((v, k, name.clone()));
        }
        let mut facet_entries = Vec::new();
        for (name, value) in &self.facets {
            let k = bom.push(name.clone());
            let v = bom.push(value.clone());
            facet_entries.push((v, k, name.clone()));
        }
        let keyformat = bom.push(keyformat_block());
        let mut rend_entries = Vec::new();
        for r in &self.renditions {
            let kb = r.key_bytes();
            let k = bom.push(kb.clone());
            let v = bom.push(r.csi.clone());
            rend_entries.push((v, k, kb));
        }
        let extmeta = bom.push(extended_metadata(
            "",
            &self.platform_version,
            &self.platform,
            &self.authoring_tool,
        ));
        let bmk_tree = bom.alloc();
        let bmk_leaf = bom.alloc();
        let mut bmk_entries = Vec::new();
        for id in &self.identifiers {
            let v = bom.push(self.bitmap_key_value(*id));
            bmk_entries.push((v, u32::from(*id)));
        }

        bom.set(carheader, self.carheader(self.renditions.len() as u32));
        set_tree(&mut bom, rend_tree, rend_leaf, &rend_entries)?;
        set_tree(&mut bom, facet_tree, facet_leaf, &facet_entries)?;
        set_tree(&mut bom, app_tree, app_leaf, &app_entries)?;
        // BITMAPKEYS: inline u32 keys (isPathInternal = 1), blockSize 1024,
        // key length field 0, no key copy (§3.6).
        bom.set(
            bmk_tree,
            tree_header(
                bmk_leaf,
                BITMAPKEYS_BLOCK_SIZE,
                bmk_entries.len() as u32,
                true,
                0,
            ),
        );
        let pairs: Vec<(u32, u32)> = bmk_entries.clone();
        bom.set(bmk_leaf, leaf_block(&pairs, BITMAPKEYS_BLOCK_SIZE, None)?);

        let vars = [
            ("CARHEADER", carheader),
            ("RENDITIONS", rend_tree),
            ("FACETKEYS", facet_tree),
            ("APPEARANCEKEYS", app_tree),
            ("KEYFORMAT", keyformat),
            ("EXTENDED_METADATA", extmeta),
            ("BITMAPKEYS", bmk_tree),
        ];
        Ok(bom.finish(&vars))
    }

    /// CARHEADER, 436 bytes little-endian (§3.1). Timestamp, UUID and checksum
    /// are zero, as in Xcode 26.3 output.
    fn carheader(&self, rendition_count: u32) -> Vec<u8> {
        let mut v = Vec::with_capacity(CARHEADER_LEN);
        v.extend_from_slice(b"RATC");
        put_u32(&mut v, COREUI_VERSION);
        put_u32(&mut v, STORAGE_VERSION);
        put_u32(&mut v, 0); // storageTimestamp
        put_u32(&mut v, rendition_count);
        put_fixed_str(&mut v, &self.main_version, 128);
        put_fixed_str(&mut v, &self.version_string, 256);
        v.extend_from_slice(&[0u8; 16]); // uuid
        put_u32(&mut v, 0); // associatedChecksum
        put_u32(&mut v, SCHEMA_VERSION);
        put_u32(&mut v, COLOR_SPACE_ID);
        put_u32(&mut v, KEY_SEMANTICS);
        debug_assert_eq!(v.len(), CARHEADER_LEN);
        v
    }

    /// BITMAPKEYS value: `u32 1, u32 0, u32 len, u32 count, count × mask`,
    /// with `len = 4·(1 + count)`; 48 bytes for 8 tokens, as in the Apple
    /// template. Each mask ORs `1 << value` over the facet's renditions, in
    /// KEYFORMAT order; identifier, element and part are `0xFFFFFFFF`. Note: §3.6
    /// of the research reads the final word as a separate trailing `1`, but it is
    /// the `state` mask (byte count `12 + len`, e.g. Screen Time 64 = 12 + 52).
    fn bitmap_key_value(&self, identifier: u16) -> Vec<u8> {
        let mine: Vec<&Rendition> = self
            .renditions
            .iter()
            .filter(|r| r.attr(attr::IDENTIFIER) == identifier)
            .collect();
        let masks: Vec<u32> = KEY_FORMAT
            .iter()
            .map(|a| match *a {
                attr::IDENTIFIER | attr::ELEMENT | attr::PART => u32::MAX,
                _ => mine.iter().fold(0u32, |m, r| {
                    m | 1u32.checked_shl(u32::from(r.attr(*a))).unwrap_or(0)
                }),
            })
            .collect();
        let mut v = Vec::new();
        put_u32(&mut v, 1);
        put_u32(&mut v, 0);
        put_u32(&mut v, ((masks.len() + 1) * 4) as u32);
        put_u32(&mut v, masks.len() as u32);
        for m in masks {
            put_u32(&mut v, m);
        }
        v
    }
}

fn keyformat_block() -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"tmfk");
    put_u32(&mut v, 0);
    put_u32(&mut v, KEY_FORMAT.len() as u32);
    for a in KEY_FORMAT {
        put_u32(&mut v, a);
    }
    v
}

/// EXTENDED_METADATA (§3.2): `META`, then four 256-byte slots: thinning
/// parameters (252 bytes at offset 4), then platform version, platform and
/// authoring tool (each 4 zero bytes and 252 bytes of NUL-padded text), then
/// 4 zero bytes. 1028 bytes in all.
fn extended_metadata(
    thinning: &str,
    platform_version: &str,
    platform: &str,
    tool: &str,
) -> Vec<u8> {
    let mut v = Vec::with_capacity(EXTENDED_METADATA_LEN);
    v.extend_from_slice(b"META");
    put_fixed_str(&mut v, thinning, 252);
    for s in [platform_version, platform, tool] {
        put_u32(&mut v, 0);
        put_fixed_str(&mut v, s, 252);
    }
    put_u32(&mut v, 0);
    debug_assert_eq!(v.len(), EXTENDED_METADATA_LEN);
    v
}

/// Fill a key/value tree with one leaf. `entries` = (value block, key block, key bytes).
fn set_tree(
    bom: &mut BomBuilder,
    tree: u32,
    leaf: u32,
    entries: &[(u32, u32, Vec<u8>)],
) -> Result<()> {
    let fixed = entries
        .first()
        .map(|e| e.2.len())
        .filter(|l| entries.iter().all(|e| e.2.len() == *l));
    let (key_len_field, copy) = match fixed {
        Some(l) => (
            l as u32,
            Some(
                entries
                    .iter()
                    .flat_map(|e| e.2.iter().copied())
                    .collect::<Vec<u8>>(),
            ),
        ),
        None => (u32::MAX, None),
    };
    bom.set(
        tree,
        tree_header(
            leaf,
            TREE_BLOCK_SIZE,
            entries.len() as u32,
            false,
            key_len_field,
        ),
    );
    let pairs: Vec<(u32, u32)> = entries.iter().map(|e| (e.0, e.1)).collect();
    bom.set(leaf, leaf_block(&pairs, TREE_BLOCK_SIZE, copy.as_deref())?);
    Ok(())
}

/// `tree` header, 29 bytes big-endian (§2.2).
fn tree_header(
    child: u32,
    block_size: u32,
    path_count: u32,
    internal: bool,
    key_len: u32,
) -> Vec<u8> {
    let mut v = Vec::with_capacity(29);
    v.extend_from_slice(b"tree");
    v.extend_from_slice(&1u32.to_be_bytes());
    v.extend_from_slice(&child.to_be_bytes());
    v.extend_from_slice(&block_size.to_be_bytes());
    v.extend_from_slice(&path_count.to_be_bytes());
    v.push(u8::from(internal));
    v.extend_from_slice(&key_len.to_be_bytes());
    v.extend_from_slice(&0u32.to_be_bytes());
    v
}

/// A leaf node: `u16 isLeaf=1, u16 count, u32 forward=0, u32 backward=0`, then
/// `count × {u32 value, u32 key}`, zero-padded to `block_size`. With a key copy
/// (§2.3): entries, `u32 0`, the keys, then padding; the block is
/// `block_size + keys.len()` long.
fn leaf_block(entries: &[(u32, u32)], block_size: u32, key_copy: Option<&[u8]>) -> Result<Vec<u8>> {
    let used = 12 + entries.len() * 8 + 4;
    if used > block_size as usize || entries.len() > u16::MAX as usize {
        return Err(car_err("too many entries for a single BOM leaf"));
    }
    let mut v = Vec::new();
    v.extend_from_slice(&1u16.to_be_bytes());
    v.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    v.extend_from_slice(&0u32.to_be_bytes());
    v.extend_from_slice(&0u32.to_be_bytes());
    for (val, key) in entries {
        v.extend_from_slice(&val.to_be_bytes());
        v.extend_from_slice(&key.to_be_bytes());
    }
    let mut total = block_size as usize;
    if let Some(keys) = key_copy {
        v.extend_from_slice(&0u32.to_be_bytes());
        v.extend_from_slice(keys);
        total += keys.len();
    }
    v.resize(total, 0);
    Ok(v)
}

#[derive(Default)]
struct BomBuilder {
    /// Block `i + 1`.
    blocks: Vec<Vec<u8>>,
}

impl BomBuilder {
    fn alloc(&mut self) -> u32 {
        self.blocks.push(Vec::new());
        self.blocks.len() as u32
    }
    fn push(&mut self, data: Vec<u8>) -> u32 {
        self.blocks.push(data);
        self.blocks.len() as u32
    }
    fn set(&mut self, id: u32, data: Vec<u8>) {
        self.blocks[id as usize - 1] = data;
    }

    /// Lay out the file as Apple does (§2.1): 32-byte header, zeros to 512,
    /// blocks in ID order at 16-byte boundaries, vars table, block index.
    fn finish(self, vars: &[(&str, u32)]) -> Vec<u8> {
        let mut out = vec![0u8; BOM_FIRST_BLOCK];
        let mut addrs = Vec::with_capacity(self.blocks.len());
        for b in &self.blocks {
            pad_to(&mut out, BOM_ALIGN);
            addrs.push((out.len() as u32, b.len() as u32));
            out.extend_from_slice(b);
        }
        pad_to(&mut out, BOM_ALIGN);
        let var_off = out.len();
        out.extend_from_slice(&(vars.len() as u32).to_be_bytes());
        for (name, id) in vars {
            out.extend_from_slice(&id.to_be_bytes());
            out.push(name.len() as u8);
            out.extend_from_slice(name.as_bytes());
        }
        let var_len = out.len() - var_off;
        pad_to(&mut out, BOM_ALIGN);
        let idx_off = out.len();
        let slots = (self.blocks.len() + 1).div_ceil(BOM_INDEX_SLOTS).max(1) * BOM_INDEX_SLOTS;
        out.extend_from_slice(&(slots as u32).to_be_bytes());
        out.extend_from_slice(&[0u8; 8]); // block 0 is null
        for (a, l) in &addrs {
            out.extend_from_slice(&a.to_be_bytes());
            out.extend_from_slice(&l.to_be_bytes());
        }
        out.resize(
            out.len() + (slots - 1 - addrs.len()) * 8 + BOM_INDEX_TAIL,
            0,
        );
        let idx_len = out.len() - idx_off;

        let mut h = Vec::with_capacity(32);
        h.extend_from_slice(b"BOMStore");
        for x in [
            1u32,
            self.blocks.len() as u32,
            idx_off as u32,
            idx_len as u32,
            var_off as u32,
            var_len as u32,
        ] {
            h.extend_from_slice(&x.to_be_bytes());
        }
        out[..32].copy_from_slice(&h);
        out
    }
}

fn pad_to(v: &mut Vec<u8>, align: usize) {
    let n = v.len().div_ceil(align) * align;
    v.resize(n, 0);
}

fn put_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_fixed_str(v: &mut Vec<u8>, s: &str, len: usize) {
    let b = s.as_bytes();
    let n = b.len().min(len.saturating_sub(1));
    v.extend_from_slice(&b[..n]);
    v.resize(v.len() + (len - n), 0);
}

// ---------------------------------------------------------------------------
// Image helpers
// ---------------------------------------------------------------------------

struct RgbaImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// Decode any PNG to 8-bit RGBA. The pixels are taken as sRGB: embedded ICC
/// profiles and gAMA are ignored.
fn decode_png_rgba(bytes: &[u8]) -> Result<RgbaImage> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec
        .read_info()
        .map_err(|e| car_err(format!("icon is not a valid PNG: {e}")))?;
    // Bound the allocation before decoding (no image here needs more than 4096²).
    let (iw, ih) = (reader.info().width, reader.info().height);
    if iw > 4096 || ih > 4096 {
        return Err(car_err(format!(
            "icon PNG is {iw}x{ih}; expected 1024x1024"
        )));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| car_err("icon PNG too large"))?;
    let mut buf = vec![0u8; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| car_err(format!("icon PNG decode: {e}")))?;
    let (w, h) = (info.width, info.height);
    let n = w as usize * h as usize;
    let data = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Indexed => return Err(car_err("indexed PNG was not expanded")),
    };
    if info.bit_depth != png::BitDepth::Eight || rgba.len() != n * 4 {
        return Err(car_err("unexpected PNG pixel layout after normalisation"));
    }
    Ok(RgbaImage {
        width: w,
        height: h,
        rgba,
    })
}

fn encode_png_rgb(rgb: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc
            .write_header()
            .map_err(|e| car_err(format!("png encode: {e}")))?;
        wr.write_image_data(rgb)
            .map_err(|e| car_err(format!("png encode: {e}")))?;
    }
    Ok(out)
}

fn lanczos3(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else if x.abs() < 3.0 {
        let px = PI * x;
        3.0 * px.sin() * (px / 3.0).sin() / (px * px)
    } else {
        0.0
    }
}

/// Per output index: (first source index, normalised weights).
fn lanczos_weights(src: usize, dst: usize) -> Vec<(usize, Vec<f64>)> {
    let scale = src as f64 / dst as f64;
    let fs = scale.max(1.0);
    let support = 3.0 * fs;
    (0..dst)
        .map(|i| {
            let center = (i as f64 + 0.5) * scale;
            let lo = ((center - support).floor().max(0.0)) as usize;
            let hi = ((center + support).ceil() as usize).min(src);
            let mut w: Vec<f64> = (lo..hi)
                .map(|j| lanczos3((j as f64 + 0.5 - center) / fs))
                .collect();
            let sum: f64 = w.iter().sum();
            if sum != 0.0 {
                w.iter_mut().for_each(|x| *x /= sum);
            }
            (lo, w)
        })
        .collect()
}

/// Separable Lanczos-3 resample of an 8-bit RGB image, done in gamma-encoded
/// sRGB like most image tools. Apple does not document its resampler, so
/// loose-icon pixels will differ slightly from actool's.
fn resize_rgb_lanczos3(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    let wx = lanczos_weights(sw, dw);
    let wy = lanczos_weights(sh, dh);
    // Horizontal pass: sh × dw × 3 floats.
    let mut tmp = vec![0f64; sh * dw * 3];
    for y in 0..sh {
        let row = &src[y * sw * 3..(y + 1) * sw * 3];
        for (x, (lo, w)) in wx.iter().enumerate() {
            let mut acc = [0f64; 3];
            for (k, wk) in w.iter().enumerate() {
                let p = &row[(lo + k) * 3..(lo + k) * 3 + 3];
                for c in 0..3 {
                    acc[c] += wk * f64::from(p[c]);
                }
            }
            tmp[(y * dw + x) * 3..(y * dw + x) * 3 + 3].copy_from_slice(&acc);
        }
    }
    let mut out = vec![0u8; dh * dw * 3];
    for (y, (lo, w)) in wy.iter().enumerate() {
        for x in 0..dw {
            let mut acc = [0f64; 3];
            for (k, wk) in w.iter().enumerate() {
                let i = ((lo + k) * dw + x) * 3;
                for c in 0..3 {
                    acc[c] += wk * tmp[i + c];
                }
            }
            for c in 0..3 {
                out[(y * dw + x) * 3 + c] = acc[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Reader
// ---------------------------------------------------------------------------

/// Parse an `Assets.car` (ours or Apple's) into a [`CarSummary`]. Bitmap
/// renditions are fully decompressed and each chunk is checked to be
/// `rows × bytesPerRow` bytes. Malformed input returns an error, never panics.
pub fn parse_car(bytes: &[u8]) -> Result<CarSummary> {
    let bom = Bom::parse(bytes)?;
    let mut s = CarSummary {
        vars: bom.vars.iter().map(|(n, _)| n.clone()).collect(),
        block_count: bom.block_count,
        index_slots: bom.index.len() as u32,
        index_len: bom.index_len,
        ..Default::default()
    };
    let mut prev = 0u32;
    s.blocks_aligned = true;
    s.blocks_in_id_order = true;
    for (a, l) in &bom.index {
        if *a == 0 && *l == 0 {
            continue;
        }
        if (*a as usize) < BOM_FIRST_BLOCK || (*a as usize) & (BOM_ALIGN - 1) != 0 {
            s.blocks_aligned = false;
        }
        if *a < prev {
            s.blocks_in_id_order = false;
        }
        prev = *a;
    }

    let hdr = bom.var_block("CARHEADER")?;
    if hdr.len() < CARHEADER_LEN || &hdr[..4] != b"RATC" {
        return Err(car_err("CARHEADER missing or not 'RATC'"));
    }
    let mut uuid = [0u8; 16];
    uuid.copy_from_slice(&hdr[404..420]);
    s.header = CarHeaderSummary {
        coreui_version: le32(hdr, 4)?,
        storage_version: le32(hdr, 8)?,
        storage_timestamp: le32(hdr, 12)?,
        rendition_count: le32(hdr, 16)?,
        main_version: cstr(&hdr[20..148]),
        version_string: cstr(&hdr[148..404]),
        uuid,
        associated_checksum: le32(hdr, 420)?,
        schema_version: le32(hdr, 424)?,
        color_space_id: le32(hdr, 428)?,
        key_semantics: le32(hdr, 432)?,
    };

    let kf = bom.var_block("KEYFORMAT")?;
    if kf.len() < 12 || &kf[..4] != b"tmfk" {
        return Err(car_err("KEYFORMAT missing or not 'tmfk'"));
    }
    let n = le32(kf, 8)? as usize;
    s.key_format = (0..n)
        .map(|i| le32(kf, 12 + 4 * i))
        .collect::<Result<_>>()?;

    if let Ok(em) = bom.var_block("EXTENDED_METADATA") {
        if em.len() >= EXTENDED_METADATA_LEN && &em[..4] == b"META" {
            s.thinning_parameters = cstr(&em[4..0x100]);
            s.platform_version = cstr(&em[0x104..0x200]);
            s.platform = cstr(&em[0x204..0x300]);
            s.authoring_tool = cstr(&em[0x304..0x400]);
        }
    }

    if bom.has_var("FACETKEYS") {
        let (t, entries) = bom.tree("FACETKEYS")?;
        s.trees.push(t);
        for (k, v) in entries {
            let name = String::from_utf8_lossy(&k).into_owned();
            let hx = le16(&v, 0)?;
            let hy = le16(&v, 2)?;
            let cnt = le16(&v, 4)? as usize;
            let attrs = (0..cnt)
                .map(|i| Ok((le16(&v, 6 + 4 * i)?, le16(&v, 8 + 4 * i)?)))
                .collect::<Result<_>>()?;
            s.facets.push(FacetSummary {
                name,
                hotspot: (hx, hy),
                attributes: attrs,
            });
        }
    }
    if bom.has_var("APPEARANCEKEYS") {
        let (t, entries) = bom.tree("APPEARANCEKEYS")?;
        s.trees.push(t);
        for (k, v) in entries {
            s.appearances
                .push((String::from_utf8_lossy(&k).into_owned(), le16(&v, 0)?));
        }
    }
    if bom.has_var("BITMAPKEYS") {
        let (t, entries) = bom.tree("BITMAPKEYS")?;
        s.trees.push(t);
        for (k, v) in entries {
            let key = u32::from_be_bytes(
                k.as_slice()
                    .try_into()
                    .map_err(|_| car_err("BITMAPKEYS key"))?,
            );
            let words = v
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect();
            s.bitmap_keys.push((key, words));
        }
    }
    let (t, entries) = bom.tree("RENDITIONS")?;
    s.trees.push(t);
    for (k, v) in entries {
        if k.len() != s.key_format.len() * 2 {
            return Err(car_err("rendition key length does not match KEYFORMAT"));
        }
        let key = s
            .key_format
            .iter()
            .enumerate()
            .map(|(i, a)| Ok((*a, le16(&k, 2 * i)?)))
            .collect::<Result<_>>()?;
        s.renditions.push(parse_csi(&v, key)?);
    }
    Ok(s)
}

fn parse_csi(b: &[u8], key: Vec<(u32, u16)>) -> Result<RenditionSummary> {
    if b.len() < CSI_HEADER_LEN || &b[..4] != b"ISTC" {
        return Err(car_err("rendition is not a CSI ('ISTC')"));
    }
    let tlv_len = le32(b, 168)? as usize;
    let body_len = le32(b, 180)? as usize;
    let tlv_end = CSI_HEADER_LEN
        .checked_add(tlv_len)
        .filter(|e| *e <= b.len())
        .ok_or_else(|| car_err("CSI TLV"))?;
    let mut tlvs = Vec::new();
    let mut p = CSI_HEADER_LEN;
    while p + 8 <= tlv_end {
        let ty = le32(b, p)?;
        let l = le32(b, p + 4)? as usize;
        let end = (p + 8)
            .checked_add(l)
            .filter(|e| *e <= tlv_end)
            .ok_or_else(|| car_err("CSI TLV entry"))?;
        tlvs.push((ty, b[p + 8..end].to_vec()));
        p = end;
    }
    let body_end = tlv_end
        .checked_add(body_len)
        .filter(|e| *e <= b.len())
        .ok_or_else(|| car_err("CSI body"))?;
    let body = &b[tlv_end..body_end];
    let mut pf = [0u8; 4];
    pf.copy_from_slice(&b[24..28]);
    let width = le32(b, 12)?;
    let height = le32(b, 16)?;
    let layout = le16(b, 36)?;
    let parsed_body = if body.len() >= 16 && &body[..4] == b"MLEC" {
        let bpr = tlvs
            .iter()
            .find(|(t, _)| *t == 1007)
            .map(|(_, d)| le32(d, 0))
            .transpose()?
            .unwrap_or(width.saturating_mul(4));
        parse_mlec(body, bpr, height)?
    } else if body.len() >= 12 && &body[..4] == b"SISM" {
        let n = le32(body, 8)? as usize;
        let list = (0..n)
            .map(|i| {
                Ok((
                    le32(body, 12 + 12 * i)?,
                    le32(body, 16 + 12 * i)?,
                    le32(body, 20 + 12 * i)?,
                ))
            })
            .collect::<Result<_>>()?;
        RenditionBody::MultisizeIndex(list)
    } else {
        RenditionBody::Other(body.to_vec())
    };
    Ok(RenditionSummary {
        key,
        name: cstr(&b[40..168]),
        flags: le32(b, 8)?,
        width,
        height,
        scale_x100: le32(b, 20)?,
        pixel_format: pf,
        color_space: le32(b, 28)?,
        layout,
        tlvs,
        body: parsed_body,
    })
}

fn parse_mlec(body: &[u8], bpr: u32, height: u32) -> Result<RenditionBody> {
    let alpha_word = le32(body, 4)?;
    let compression = le32(body, 8)?;
    if compression != COMPRESSION_LZFSE {
        // Other codecs (e.g. 11 = deepmap2) use other chunk layouts; not decoded.
        return Ok(RenditionBody::Bitmap {
            alpha_word,
            compression,
            bytes_per_row: bpr,
            chunk_rows: vec![],
            pixels: vec![],
        });
    }
    let chunks = le32(body, 12)? as usize;
    let mut p = 16;
    let mut chunk_rows = Vec::new();
    let mut pixels = Vec::new();
    for _ in 0..chunks {
        if body.get(p..p + 4) != Some(b"KCBC".as_slice()) {
            return Err(car_err("MLEC chunk is not 'KCBC'"));
        }
        let rows = le32(body, p + 12)?;
        let len = le32(body, p + 16)? as usize;
        let data = body
            .get(p + 20..p + 20 + len)
            .ok_or_else(|| car_err("KCBC chunk truncated"))?;
        let expect = rows as usize * bpr as usize;
        let mut out = Vec::with_capacity(expect);
        lzfse_rust::decode_bytes(data, &mut out)
            .map_err(|e| car_err(format!("lzfse decode: {e}")))?;
        if out.len() != expect {
            return Err(car_err(format!(
                "KCBC chunk decoded to {} bytes, expected {rows} rows x {bpr}",
                out.len()
            )));
        }
        pixels.extend_from_slice(&out);
        chunk_rows.push(rows);
        p += 20 + len;
    }
    if chunk_rows.iter().sum::<u32>() != height {
        return Err(car_err(
            "MLEC chunk rows do not add up to the bitmap height",
        ));
    }
    Ok(RenditionBody::Bitmap {
        alpha_word,
        compression,
        bytes_per_row: bpr,
        chunk_rows,
        pixels,
    })
}

struct Bom<'a> {
    data: &'a [u8],
    block_count: u32,
    index: Vec<(u32, u32)>,
    index_len: u32,
    vars: Vec<(String, u32)>,
}

impl<'a> Bom<'a> {
    fn parse(data: &'a [u8]) -> Result<Self> {
        if data.len() < 32 || &data[..8] != b"BOMStore" {
            return Err(car_err("not a BOMStore file"));
        }
        let block_count = be32(data, 12)?;
        let idx_off = be32(data, 16)? as usize;
        let index_len = be32(data, 20)?;
        let var_off = be32(data, 24)? as usize;
        let n = be32(data, idx_off)? as usize;
        if n > data.len() / 8 {
            return Err(car_err("BOM index count out of range"));
        }
        let index = (0..n)
            .map(|i| {
                Ok((
                    be32(data, idx_off + 4 + 8 * i)?,
                    be32(data, idx_off + 8 + 8 * i)?,
                ))
            })
            .collect::<Result<_>>()?;
        let nv = be32(data, var_off)? as usize;
        let mut vars = Vec::new();
        let mut p = var_off + 4;
        for _ in 0..nv.min(1024) {
            let id = be32(data, p)?;
            let l = *data
                .get(p + 4)
                .ok_or_else(|| car_err("BOM vars truncated"))? as usize;
            let name = data
                .get(p + 5..p + 5 + l)
                .ok_or_else(|| car_err("BOM vars truncated"))?;
            vars.push((String::from_utf8_lossy(name).into_owned(), id));
            p += 5 + l;
        }
        Ok(Bom {
            data,
            block_count,
            index,
            index_len,
            vars,
        })
    }

    fn block(&self, id: u32) -> Result<&'a [u8]> {
        let (a, l) = *self
            .index
            .get(id as usize)
            .ok_or_else(|| car_err(format!("BOM block {id} out of range")))?;
        self.data
            .get(a as usize..a as usize + l as usize)
            .ok_or_else(|| car_err(format!("BOM block {id} truncated")))
    }

    fn has_var(&self, name: &str) -> bool {
        self.vars.iter().any(|(n, _)| n == name)
    }

    fn var_block(&self, name: &str) -> Result<&'a [u8]> {
        let id = self.vars.iter().find(|(n, _)| n == name).map(|(_, id)| *id);
        self.block(id.ok_or_else(|| car_err(format!("BOM var {name} missing")))?)
    }

    /// Walk a tree: descend to the leftmost leaf, then follow forward links.
    /// Returns (layout summary, [(key bytes, value bytes)]).
    #[allow(clippy::type_complexity)]
    fn tree(&self, name: &str) -> Result<(TreeSummary, Vec<(Vec<u8>, Vec<u8>)>)> {
        let t = self.var_block(name)?;
        if t.len() < 29 || &t[..4] != b"tree" {
            return Err(car_err(format!("{name} is not a BOM tree")));
        }
        let mut sum = TreeSummary {
            name: name.to_string(),
            block_size: be32(t, 12)?,
            path_count: be32(t, 16)?,
            path_internal: t[20] != 0,
            key_len_field: be32(t, 21)?,
            key_copy_present: true,
            keys_sorted: true,
            ..Default::default()
        };
        let mut node_id = be32(t, 8)?;
        let mut guard = 0;
        loop {
            let node = self.block(node_id)?;
            if be16(node, 0)? == 1 {
                break;
            }
            if be16(node, 2)? == 0 {
                return Err(car_err(format!("{name}: empty internal node")));
            }
            node_id = be32(node, 12)?;
            guard += 1;
            if guard > 64 {
                return Err(car_err(format!("{name}: tree too deep")));
            }
        }
        let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        let mut leaves = 0;
        loop {
            let node = self.block(node_id)?;
            let count = be16(node, 2)? as usize;
            let fwd = be32(node, 4)?;
            let mut keys_here = Vec::new();
            for i in 0..count {
                let v = be32(node, 12 + 8 * i)?;
                let k = be32(node, 16 + 8 * i)?;
                let key = if sum.path_internal {
                    k.to_be_bytes().to_vec()
                } else {
                    self.block(k)?.to_vec()
                };
                keys_here.extend_from_slice(&key);
                out.push((key, self.block(v)?.to_vec()));
            }
            let copy_at = 12 + 8 * count;
            let has_copy = !sum.path_internal
                && !keys_here.is_empty()
                && node.get(copy_at..copy_at + 4) == Some([0u8; 4].as_slice())
                && node.get(copy_at + 4..copy_at + 4 + keys_here.len())
                    == Some(keys_here.as_slice())
                && node.len() == sum.block_size as usize + keys_here.len();
            sum.key_copy_present &= has_copy;
            sum.leaf_lens.push(node.len() as u32);
            leaves += 1;
            if fwd == 0 || leaves > 100_000 {
                break;
            }
            node_id = fwd;
        }
        sum.leaves = leaves;
        sum.keys_sorted = out.windows(2).all(|w| w[0].0 <= w[1].0);
        Ok((sum, out))
    }
}

fn be16(b: &[u8], o: usize) -> Result<u16> {
    b.get(o..o + 2)
        .map(|s| u16::from_be_bytes([s[0], s[1]]))
        .ok_or_else(|| car_err("truncated"))
}
fn be32(b: &[u8], o: usize) -> Result<u32> {
    b.get(o..o + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| car_err("truncated"))
}
fn le16(b: &[u8], o: usize) -> Result<u16> {
    b.get(o..o + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| car_err("truncated"))
}
fn le32(b: &[u8], o: usize) -> Result<u32> {
    b.get(o..o + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| car_err("truncated"))
}
fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic opaque 1024×1024 test icon.
    pub(super) fn test_png(alpha: u8) -> Vec<u8> {
        let (w, h) = (1024u32, 1024u32);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let d = ((x as i32 - 512).pow(2) + (y as i32 - 512).pow(2)) < 300 * 300;
                rgba.extend_from_slice(&[
                    (x / 4) as u8,
                    (y / 4) as u8,
                    if d { 240 } else { 30 },
                    alpha,
                ]);
            }
        }
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&rgba).unwrap();
        }
        out
    }

    fn build(layout: IconLayout) -> CarOutput {
        let opts = CarOptions {
            layout,
            ..CarOptions::ios("17.0")
        };
        build_app_icon_car(
            &IconSource {
                png_1024: test_png(255),
            },
            &opts,
        )
        .unwrap()
    }

    #[test]
    fn writes_apple_container_layout() {
        let out = build(IconLayout::PerIdiomMaster);
        let s = parse_car(&out.car_bytes).unwrap();
        assert_eq!(
            s.vars,
            [
                "CARHEADER",
                "RENDITIONS",
                "FACETKEYS",
                "APPEARANCEKEYS",
                "KEYFORMAT",
                "EXTENDED_METADATA",
                "BITMAPKEYS"
            ]
        );
        assert!(s.blocks_aligned && s.blocks_in_id_order);
        assert_eq!(s.index_slots, 256);
        assert_eq!(s.index_len, 4 + 256 * 8 + 20);
        let b = &out.car_bytes;
        assert!(b[32..512].iter().all(|x| *x == 0));
        assert_eq!(s.header.coreui_version, 975);
        assert_eq!(s.header.storage_version, 17);
        assert_eq!(s.header.storage_timestamp, 0);
        assert_eq!(s.header.uuid, [0; 16]);
        assert_eq!(s.header.schema_version, 2);
        assert_eq!(s.header.key_semantics, 2);
        assert_eq!(s.header.rendition_count, 4);
        assert!(s.header.main_version.contains("macbox-publish"));
        assert_eq!(s.key_format, KEY_FORMAT);
        assert_eq!(s.platform, "ios");
        assert_eq!(s.platform_version, "17.0");
    }

    #[test]
    fn fixed_key_trees_carry_key_copy() {
        let s = parse_car(&build(IconLayout::PerIdiomMaster).car_bytes).unwrap();
        for t in &s.trees {
            assert!(t.keys_sorted, "{} sorted", t.name);
            match t.name.as_str() {
                "RENDITIONS" => {
                    assert_eq!(t.key_len_field, 16);
                    assert!(t.key_copy_present);
                    assert_eq!(t.leaf_lens, vec![4096 + 4 * 16]);
                }
                "FACETKEYS" => {
                    assert_eq!(t.key_len_field, 7);
                    assert!(t.key_copy_present);
                    assert_eq!(t.leaf_lens, vec![4096 + 7]);
                }
                "APPEARANCEKEYS" => {
                    assert_eq!(t.key_len_field, 15);
                    assert_eq!(t.leaf_lens, vec![4096 + 15]);
                }
                "BITMAPKEYS" => {
                    assert!(t.path_internal);
                    assert_eq!((t.block_size, t.key_len_field), (1024, 0));
                    assert_eq!(t.leaf_lens, vec![1024]);
                }
                other => panic!("unexpected tree {other}"),
            }
        }
    }

    #[test]
    fn facet_and_bitmapkeys_match_apple_encoding() {
        let s = parse_car(&build(IconLayout::PerIdiomMaster).car_bytes).unwrap();
        assert_eq!(s.facets.len(), 1);
        assert_eq!(s.facets[0].name, "AppIcon");
        assert_eq!(s.facets[0].attributes, vec![(1, 85), (2, 220), (17, 6849)]);
        assert_eq!(s.appearances, vec![("UIAppearanceAny".to_string(), 0)]);
        // [1, 0, len, count, scale, idiom, subtype, dim2, id, element, part, state]
        let m = u32::MAX;
        assert_eq!(
            s.bitmap_keys,
            vec![(6849, vec![1, 0, 36, 8, 0b10, 0b110, 1, 0b11, m, m, m, 1])]
        );
        let u = parse_car(&build(IconLayout::Universal).car_bytes).unwrap();
        assert_eq!(u.bitmap_keys[0].1[5], 1, "universal idiom mask");
        assert_eq!(u.header.rendition_count, 2);
    }

    #[test]
    fn renditions_roundtrip_pixels() {
        let png = test_png(255);
        let img = decode_png_rgba(&png).unwrap();
        let s = parse_car(&build(IconLayout::PerIdiomMaster).car_bytes).unwrap();
        let mut bitmaps = 0;
        for r in &s.renditions {
            assert_eq!(r.attr(attr::IDENTIFIER), Some(6849));
            match &r.body {
                RenditionBody::Bitmap {
                    alpha_word,
                    compression,
                    bytes_per_row,
                    chunk_rows,
                    pixels,
                } => {
                    bitmaps += 1;
                    assert_eq!(
                        (r.width, r.height, r.scale_x100, r.layout),
                        (1024, 1024, 100, 12)
                    );
                    assert_eq!(&r.pixel_format, b"BGRA");
                    assert_eq!((*alpha_word, *compression, *bytes_per_row), (1, 4, 4096));
                    assert_eq!(chunk_rows, &vec![341, 341, 341, 1]);
                    let tl: Vec<u32> = r.tlvs.iter().map(|t| t.0).collect();
                    assert_eq!(tl, vec![1001, 1003, 1004, 1006, 1007]);
                    assert_eq!(r.attr(attr::DIMENSION2), Some(1));
                    assert_eq!(r.attr(attr::PART), Some(220));
                    for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                        let s = &img.rgba[i * 4..i * 4 + 4];
                        assert_eq!(*p, [s[2], s[1], s[0], s[3]]);
                    }
                }
                RenditionBody::MultisizeIndex(list) => {
                    assert_eq!(list, &vec![(1024, 1024, 1)]);
                    assert_eq!(
                        (r.layout, r.attr(attr::PART), r.attr(attr::DIMENSION2)),
                        (1010, Some(218), Some(0))
                    );
                    assert_eq!(r.name, "AppIcon");
                }
                RenditionBody::Other(_) => panic!("unexpected body"),
            }
        }
        assert_eq!(bitmaps, 2);
        let idioms: Vec<u16> = s
            .renditions
            .iter()
            .filter_map(|r| r.attr(attr::IDIOM))
            .collect();
        assert_eq!(idioms, vec![1, 1, 2, 2]);
    }

    #[test]
    fn output_is_deterministic() {
        assert_eq!(
            build(IconLayout::PerIdiomMaster).car_bytes,
            build(IconLayout::PerIdiomMaster).car_bytes
        );
    }

    #[test]
    fn plist_and_loose_icons() {
        let out = build(IconLayout::PerIdiomMaster);
        let keys: Vec<&str> = out
            .info_plist_additions
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(
            keys,
            ["CFBundleIconName", "CFBundleIcons", "CFBundleIcons~ipad"]
        );
        let PlistValue::Dict(ipad) = &out.info_plist_additions[2].1 else {
            panic!()
        };
        let Some(PlistValue::Dict(primary)) = ipad.get("CFBundlePrimaryIcon") else {
            panic!()
        };
        assert_eq!(primary.get_str("CFBundleIconName"), Some("AppIcon"));
        assert_eq!(
            primary.get("CFBundleIconFiles"),
            Some(&PlistValue::Array(vec![
                "AppIcon60x60".into(),
                "AppIcon76x76".into()
            ]))
        );
        let names: Vec<&str> = out.extra_files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["AppIcon60x60@2x.png", "AppIcon76x76@2x~ipad.png"]);
        let small = decode_png_rgba(&out.extra_files[1].1).unwrap();
        assert_eq!((small.width, small.height), (152, 152));
        // Centre of the test icon is the bright disc.
        let c = &small.rgba[(76 * 152 + 76) * 4..(76 * 152 + 76) * 4 + 4];
        assert!(c[2] > 200 && c[3] == 255, "{c:?}");

        let opts = CarOptions {
            loose_icons: false,
            ..CarOptions::ios("17.0")
        };
        let out = build_app_icon_car(
            &IconSource {
                png_1024: test_png(255),
            },
            &opts,
        )
        .unwrap();
        assert!(out.extra_files.is_empty());
    }

    #[test]
    fn rejects_bad_input() {
        let opts = CarOptions::ios("17.0");
        let e = build_app_icon_car(
            &IconSource {
                png_1024: test_png(254),
            },
            &opts,
        )
        .unwrap_err();
        assert!(e.to_string().contains("transparent"), "{e}");
        assert!(build_app_icon_car(
            &IconSource {
                png_1024: vec![1, 2, 3]
            },
            &opts
        )
        .is_err());
        let small = encode_png_rgb(&[0; 3 * 4], 2, 2).unwrap();
        assert!(build_app_icon_car(&IconSource { png_1024: small }, &opts).is_err());
        let o = CarOptions {
            icon_name: "Icon".into(),
            ..CarOptions::ios("17.0")
        };
        assert!(build_app_icon_car(
            &IconSource {
                png_1024: test_png(255)
            },
            &o
        )
        .is_err());
        let o = CarOptions {
            deployment_target: "17;0".into(),
            ..CarOptions::ios("17.0")
        };
        assert!(build_app_icon_car(
            &IconSource {
                png_1024: test_png(255)
            },
            &o
        )
        .is_err());
    }

    #[test]
    fn parser_rejects_garbage_without_panicking() {
        let good = build(IconLayout::Universal).car_bytes;
        assert!(parse_car(b"nope").is_err());
        for cut in [0, 31, 600, good.len() / 2, good.len() - 1] {
            let _ = parse_car(&good[..cut]);
        }
        let mut bad = good.clone();
        for i in (0..bad.len()).step_by(997) {
            bad[i] ^= 0x5a;
        }
        let _ = parse_car(&bad);
    }

    #[test]
    fn lanczos_preserves_flat_colour() {
        let src = vec![77u8; 64 * 64 * 3];
        assert!(resize_rgb_lanczos3(&src, 64, 64, 20, 20)
            .iter()
            .all(|v| *v == 77));
    }
}
