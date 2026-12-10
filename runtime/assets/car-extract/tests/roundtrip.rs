//! Writer -> reader -> extractor round trip on the test fixtures.
use car_extract::{car, codec, extract, writer};
use std::process::Command;

#[test]
fn roundtrip_images_and_colors() {
    let dir = std::env::temp_dir().join(format!("car-extract-rt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = env!("CARGO_BIN_EXE_car-extract");
    assert!(Command::new(bin).args(["fixtures", dir.to_str().unwrap()]).status().unwrap().success());
    for platform in ["ios", "macos"] {
        let spec_path = dir.join(format!("spec-{platform}.json"));
        let spec: writer::Spec = serde_json::from_slice(&std::fs::read(&spec_path).unwrap()).unwrap();
        let bytes = writer::build(&spec, &dir).unwrap();
        let cat = car::parse(&bytes).unwrap();
        assert_eq!(cat.renditions.len(), spec.images.len() + spec.colors.len());
        // every image decodes back to the source pixels
        for im in &spec.images {
            let src = codec::decode_png(&std::fs::read(dir.join(&im.file)).unwrap()).unwrap();
            let r = cat
                .renditions
                .iter()
                .find(|r| r.facet_name.as_deref() == Some(im.name.as_str()) && r.csi_name == im.file)
                .unwrap();
            let out = codec::decode_rgba(r).unwrap();
            assert_eq!((out.width, out.height), (src.width, src.height));
            assert_eq!(out.rgba, src.rgba, "{} pixels differ", im.file);
            assert_eq!(car_extract::assetutil::template_mode(r.flags) == Some("template"), im.template);
        }
        let out = dir.join(format!("out-{platform}"));
        let st = extract::extract(&cat, &out, &Default::default()).unwrap();
        assert!(st.failed.is_empty(), "{:?}", st.failed);
        assert!(out.join("Logo.png").exists() && out.join("Logo@2x.png").exists());
        assert!(out.join("macbox-assets/img/dark/Badge@2x.png").exists());
        assert!(out.join("Device@2x~iphone.png").exists() && out.join("Device@2x~ipad.png").exists());
        let colors: serde_json::Value = serde_json::from_slice(&std::fs::read(out.join("macbox-assets/colors.json")).unwrap()).unwrap();
        assert_eq!(colors["BrandColor"]["dark"]["srgb"][0].as_f64().unwrap(), 1.0);
        assert!((colors["BrandColor"]["any"]["srgb"][2].as_f64().unwrap() - 0.9).abs() < 1e-9);
        assert_eq!(colors["WideColor"]["any"]["space"], "p3");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
