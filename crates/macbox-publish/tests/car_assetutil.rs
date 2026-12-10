//! Oracle tests for the `.car` writer (`macbox_publish::car`). They use tools
//! and Apple-built catalogs that exist only on macOS, so all are `#[ignore]`
//! and skip themselves when the tool or catalog is missing. Run them with:
//!
//! ```sh
//! cargo test -p macbox-publish --test car_assetutil -- --ignored --nocapture
//! ```
//!
//! * `assetutil_accepts_generated_car`: Apple's read-only asset catalog
//!   inspector (`/usr/bin/assetutil --info`) must parse our file and list the
//!   AppIcon renditions with the right sizes, scales and idioms. This is gate (a)
//!   of `docs/research/publish-car-format.md` §0, and is necessary but not
//!   sufficient.
//! * `structure_matches_apple_appicon_catalog`: a field-by-field structural
//!   comparison with an Apple-built, AppIcon-only iOS-family catalog read in
//!   place under /System. This is a local stand-in for gate (b); the real gate (b)
//!   diffs against the user's own actool.
//! * `reader_decodes_apple_bitmaps`: our reader decompresses Apple's own icon
//!   bitmaps chunk by chunk, so the MLEC/KCBC/LZFSE layout we write is the one
//!   Apple writes.
//! * `independent_lzfse_decoder_accepts_our_chunks`: Apple's
//!   `/usr/bin/compression_tool` decodes every LZFSE chunk we wrote.
//!
//! Generated files go to `$MACBOX_CAR_OUT_DIR`, or the system temp dir if unset.
//! Nothing Apple-built is copied anywhere.

use std::path::{Path, PathBuf};
use std::process::Command;

use macbox_publish::car::{
    attr, build_app_icon_car, parse_car, CarOptions, CarSummary, IconLayout, IconSource,
    RenditionBody, TreeSummary,
};

const ASSETUTIL: &str = "/usr/bin/assetutil";
const COMPRESSION_TOOL: &str = "/usr/bin/compression_tool";
/// AppIcon-only, iOS-family (macosx-ios) catalog built by Xcode 26.3; the
/// writer's primary template.
const APPLE_APPICON_ONLY: &str =
    "/System/Library/ExtensionKit/Extensions/EventKitUIRemoteUIExtension.appex/Contents/Resources/Assets.car";
const APPLE_SCREEN_TIME: &str =
    "/System/Library/CoreServices/Screen Time.app/Contents/Resources/Assets.car";
const APPLE_BATTERIES: &str =
    "/System/Library/CoreServices/Batteries.app/Contents/Resources/Assets.car";

fn out_dir() -> PathBuf {
    let d = std::env::var_os("MACBOX_CAR_OUT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Deterministic opaque 1024×1024 icon: gradient plus a disc.
fn icon_png() -> Vec<u8> {
    let (w, h) = (1024u32, 1024u32);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let disc = ((x as i32 - 512).pow(2) + (y as i32 - 512).pow(2)) < 300 * 300;
            rgb.extend_from_slice(&[(x / 4) as u8, (y / 4) as u8, if disc { 240 } else { 30 }]);
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgb).unwrap();
    }
    out
}

fn generate(layout: IconLayout) -> (PathBuf, Vec<u8>) {
    let opts = CarOptions {
        layout,
        ..CarOptions::ios("17.0")
    };
    let out = build_app_icon_car(
        &IconSource {
            png_1024: icon_png(),
        },
        &opts,
    )
    .unwrap();
    let name = match layout {
        IconLayout::PerIdiomMaster => "macbox-AppIcon-per-idiom.car",
        IconLayout::Universal => "macbox-AppIcon-universal.car",
    };
    let path = out_dir().join(name);
    std::fs::write(&path, &out.car_bytes).unwrap();
    (path, out.car_bytes)
}

fn present(p: &str) -> bool {
    let ok = Path::new(p).exists();
    if !ok {
        eprintln!("skipping: {p} not present (macOS-only oracle)");
    }
    ok
}

fn assetutil_info(path: &Path) -> serde_json::Value {
    let o = Command::new(ASSETUTIL)
        .arg("--info")
        .arg(path)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "assetutil failed: {stderr}");
    assert!(
        !stderr.to_lowercase().contains("error"),
        "assetutil stderr: {stderr}"
    );
    serde_json::from_slice(&o.stdout).expect("assetutil JSON")
}

#[test]
#[ignore = "needs /usr/bin/assetutil (macOS)"]
fn assetutil_accepts_generated_car() {
    if !present(ASSETUTIL) {
        return;
    }
    for (layout, idioms) in [
        (IconLayout::PerIdiomMaster, vec!["phone", "pad"]),
        (IconLayout::Universal, vec!["universal"]),
    ] {
        let (path, _) = generate(layout);
        let info = assetutil_info(&path);
        eprintln!(
            "{}:\n{}",
            path.display(),
            serde_json::to_string_pretty(&info).unwrap()
        );
        let arr = info.as_array().expect("array");
        let header = &arr[0];
        assert_eq!(header["CoreUIVersion"], 975);
        assert_eq!(header["StorageVersion"], 17);
        assert_eq!(header["SchemaVersion"], 2);
        assert_eq!(header["Platform"], "ios");
        assert_eq!(header["PlatformVersion"], "17.0");
        assert_eq!(header["Appearances"]["UIAppearanceAny"], 0);
        let kf: Vec<&str> = header["Key Format"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            kf,
            [
                "kCRThemeScaleName",
                "kCRThemeIdiomName",
                "kCRThemeSubtypeName",
                "kCRThemeDimension2Name",
                "kCRThemeIdentifierName",
                "kCRThemeElementName",
                "kCRThemePartName",
                "kCRThemeStateName"
            ]
        );
        let icons: Vec<&serde_json::Value> = arr[1..]
            .iter()
            .filter(|e| e["AssetType"] == "Icon Image")
            .collect();
        assert_eq!(icons.len(), idioms.len(), "one Icon Image per idiom");
        for (icon, idiom) in icons.iter().zip(&idioms) {
            assert_eq!(icon["Name"], "AppIcon");
            assert_eq!(icon["NameIdentifier"], 6849);
            assert_eq!(icon["Idiom"], *idiom);
            assert_eq!(icon["Icon Index"], 1);
            assert_eq!(icon["PixelWidth"], 1024);
            assert_eq!(icon["PixelHeight"], 1024);
            assert_eq!(icon["Scale"], 1);
            assert_eq!(icon["Compression"], "lzfse");
            assert_eq!(icon["Encoding"], "ARGB");
            assert_eq!(icon["Colorspace"], "srgb");
        }
        let multi: Vec<&serde_json::Value> = arr[1..]
            .iter()
            .filter(|e| e["AssetType"] == "MultiSized Image")
            .collect();
        assert_eq!(multi.len(), idioms.len(), "one MultiSized Image per idiom");
        for (m, idiom) in multi.iter().zip(&idioms) {
            assert_eq!(m["Name"], "AppIcon");
            assert_eq!(m["Idiom"], *idiom);
            let sizes = m["Sizes"].as_array().expect("Sizes");
            assert_eq!(sizes.len(), 1);
            assert_eq!(sizes[0], "1024x1024 index:1 idiom:".to_string() + idiom);
        }
    }
}

fn tree<'a>(s: &'a CarSummary, name: &str) -> &'a TreeSummary {
    s.trees
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("tree {name}"))
}

/// Compare the structure of our catalog with an Apple-built AppIcon catalog.
/// Values that legitimately differ (tool strings, platform, block numbering,
/// compressed bytes, the icon sizes Apple's source contained) are not compared.
#[test]
#[ignore = "reads an Apple-built catalog under /System (macOS)"]
fn structure_matches_apple_appicon_catalog() {
    if !present(APPLE_APPICON_ONLY) {
        return;
    }
    let apple = parse_car(&std::fs::read(APPLE_APPICON_ONLY).unwrap()).unwrap();
    let (_, bytes) = generate(IconLayout::PerIdiomMaster);
    let ours = parse_car(&bytes).unwrap();

    assert_eq!(ours.vars, apple.vars, "BOM var order");
    assert_eq!(
        (ours.index_slots, ours.index_len),
        (apple.index_slots, apple.index_len),
        "BOM index shape"
    );
    assert!(apple.blocks_aligned && apple.blocks_in_id_order);
    assert!(ours.blocks_aligned && ours.blocks_in_id_order);

    let (a, o) = (&apple.header, &ours.header);
    assert_eq!(
        (
            o.coreui_version,
            o.storage_version,
            o.storage_timestamp,
            o.uuid,
            o.associated_checksum
        ),
        (
            a.coreui_version,
            a.storage_version,
            a.storage_timestamp,
            a.uuid,
            a.associated_checksum
        )
    );
    assert_eq!(
        (o.schema_version, o.color_space_id, o.key_semantics),
        (a.schema_version, a.color_space_id, a.key_semantics)
    );
    assert_eq!(o.rendition_count as usize, ours.renditions.len());
    assert_eq!(a.rendition_count as usize, apple.renditions.len());
    assert_eq!(ours.key_format, apple.key_format, "KEYFORMAT");

    for name in ["RENDITIONS", "FACETKEYS", "APPEARANCEKEYS", "BITMAPKEYS"] {
        let (ta, to) = (tree(&apple, name), tree(&ours, name));
        assert_eq!(
            (
                to.block_size,
                to.path_internal,
                to.key_len_field,
                to.key_copy_present,
                to.keys_sorted,
                to.leaves
            ),
            (
                ta.block_size,
                ta.path_internal,
                ta.key_len_field,
                ta.key_copy_present,
                ta.keys_sorted,
                ta.leaves
            ),
            "tree {name} layout"
        );
    }
    assert_eq!(
        tree(&ours, "FACETKEYS").leaf_lens,
        tree(&apple, "FACETKEYS").leaf_lens
    );
    assert_eq!(
        tree(&ours, "APPEARANCEKEYS").leaf_lens,
        tree(&apple, "APPEARANCEKEYS").leaf_lens
    );

    assert_eq!(ours.facets, apple.facets, "FACETKEYS AppIcon value");
    assert_eq!(ours.appearances, apple.appearances);

    // BITMAPKEYS: same framing; masks differ only where the icon sizes differ.
    let (ba, bo) = (&apple.bitmap_keys[0], &ours.bitmap_keys[0]);
    assert_eq!(ba.0, bo.0);
    assert_eq!(ba.1.len(), bo.1.len());
    assert_eq!(&ba.1[..4], &bo.1[..4], "BITMAPKEYS header words");
    assert_eq!(ba.1.last(), bo.1.last());
    for (i, a) in apple.key_format.iter().enumerate() {
        if matches!(
            *a,
            attr::IDENTIFIER | attr::ELEMENT | attr::PART | attr::SUBTYPE | attr::STATE
        ) {
            assert_eq!(ba.1[4 + i], bo.1[4 + i], "mask for attribute {a}");
        }
    }

    // Renditions of the AppIcon facet: per layout, the same CSI framing.
    let apple_icon: Vec<_> = apple
        .renditions
        .iter()
        .filter(|r| r.attr(attr::IDENTIFIER) == Some(6849))
        .collect();
    for r in &ours.renditions {
        let twin = apple_icon
            .iter()
            .find(|a| a.layout == r.layout && a.attr(attr::PART) == r.attr(attr::PART))
            .unwrap_or_else(|| panic!("no Apple rendition with layout {}", r.layout));
        assert_eq!(
            (r.flags, r.pixel_format, r.color_space),
            (twin.flags, twin.pixel_format, twin.color_space)
        );
        let tl = |x: &macbox_publish::car::RenditionSummary| {
            x.tlvs.iter().map(|t| (t.0, t.1.len())).collect::<Vec<_>>()
        };
        assert_eq!(tl(r), tl(twin), "TLV types and sizes, layout {}", r.layout);
        assert_eq!(r.attr(attr::ELEMENT), twin.attr(attr::ELEMENT));
        match (&r.body, &twin.body) {
            (
                RenditionBody::Bitmap {
                    alpha_word: a1,
                    compression: c1,
                    bytes_per_row: b1,
                    chunk_rows: r1,
                    ..
                },
                RenditionBody::Bitmap {
                    alpha_word: a2,
                    compression: c2,
                    ..
                },
            ) => {
                assert_eq!((a1, c1), (a2, c2), "MLEC header");
                assert_eq!(*b1 % 32, 0);
                assert_eq!(r1, &vec![341, 341, 341, 1]);
            }
            (RenditionBody::MultisizeIndex(_), RenditionBody::MultisizeIndex(_)) => {}
            other => panic!("body kinds differ: {other:?}"),
        }
    }
}

#[test]
#[ignore = "reads Apple-built catalogs under /System (macOS)"]
fn reader_decodes_apple_bitmaps() {
    for p in [APPLE_APPICON_ONLY, APPLE_SCREEN_TIME, APPLE_BATTERIES] {
        if !present(p) {
            continue;
        }
        // parse_car decompresses every LZFSE chunk and checks rows × bytesPerRow.
        let s = parse_car(&std::fs::read(p).unwrap()).unwrap();
        let mut n = 0;
        for r in &s.renditions {
            if let RenditionBody::Bitmap {
                pixels,
                bytes_per_row,
                compression: 4,
                chunk_rows,
                ..
            } = &r.body
            {
                assert_eq!(pixels.len(), *bytes_per_row as usize * r.height as usize);
                if r.height == 1024 {
                    assert_eq!(chunk_rows, &vec![341, 341, 341, 1], "{p}");
                    let opaque = pixels.as_chunks::<4>().0.iter().all(|px| px[3] == 255);
                    eprintln!(
                        "{p}: {} 1024px flags={:#x} opaque={opaque}",
                        r.name, r.flags
                    );
                }
                n += 1;
            }
        }
        assert!(n > 0, "{p}: no LZFSE bitmaps decoded");
        eprintln!("{p}: decoded {n} LZFSE bitmaps");
    }
}

#[test]
#[ignore = "needs /usr/bin/compression_tool (macOS)"]
fn independent_lzfse_decoder_accepts_our_chunks() {
    if !present(COMPRESSION_TOOL) {
        return;
    }
    let (_, bytes) = generate(IconLayout::PerIdiomMaster);
    let s = parse_car(&bytes).unwrap();
    let dir = out_dir().join("macbox-car-chunks");
    std::fs::create_dir_all(&dir).unwrap();
    let r = s
        .renditions
        .iter()
        .find(|r| matches!(r.body, RenditionBody::Bitmap { .. }))
        .unwrap();
    let RenditionBody::Bitmap {
        bytes_per_row,
        chunk_rows,
        pixels,
        ..
    } = &r.body
    else {
        unreachable!()
    };
    // Re-extract the raw chunk streams from the file (the summary holds decoded pixels).
    let mlec = bytes.windows(4).position(|w| w == b"MLEC").unwrap();
    let mut p = mlec + 16;
    let mut decoded = Vec::new();
    for (i, rows) in chunk_rows.iter().enumerate() {
        let len = u32::from_le_bytes(bytes[p + 16..p + 20].try_into().unwrap()) as usize;
        let (src, dst) = (
            dir.join(format!("chunk{i}.lzfse")),
            dir.join(format!("chunk{i}.raw")),
        );
        std::fs::write(&src, &bytes[p + 20..p + 20 + len]).unwrap();
        let st = Command::new(COMPRESSION_TOOL)
            .args(["-decode", "-a", "lzfse", "-i"])
            .arg(&src)
            .arg("-o")
            .arg(&dst)
            .status()
            .unwrap();
        assert!(st.success(), "compression_tool failed on chunk {i}");
        let raw = std::fs::read(&dst).unwrap();
        assert_eq!(raw.len(), *rows as usize * *bytes_per_row as usize);
        decoded.extend_from_slice(&raw);
        p += 20 + len;
    }
    assert_eq!(&decoded, pixels, "Apple's decoder and ours agree");
}
