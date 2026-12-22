//! ROI projection vectors shared with the preset editor's mirror
//! (`src/lib/components/preset-editor/roi-geometry.ts`), so the area the
//! editor draws and tests is the area the runtime captures. Plus the
//! `ui_scale` serde contract that keeps older presets byte-identical.

use std::fs;
use std::path::Path;

use gr_core::{RoiGeometry, RoiRect, RoiSpec, UiScale};
use serde::Deserialize;

#[derive(Deserialize)]
struct Vectors {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    rect: RoiRect,
    geometry: RoiGeometry,
    target: [u32; 2],
    expected: [i64; 4],
}

#[test]
fn shared_vectors_project_as_worked_out_by_hand() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/roi_geometry_vectors.json");
    let text = fs::read_to_string(path).expect("geometry vectors are checked in");
    let vectors: Vectors = serde_json::from_str(&text).expect("geometry vectors parse");
    assert!(
        vectors.cases.len() >= 10,
        "the vector file must hold the cases"
    );
    for case in vectors.cases {
        let spec = RoiSpec {
            rect: case.rect,
            geometry: case.geometry,
        };
        let px = spec.to_pixels(case.target[0], case.target[1]);
        assert_eq!(
            [
                i64::from(px.x),
                i64::from(px.y),
                i64::from(px.width),
                i64::from(px.height)
            ],
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn an_anchored_geometry_without_ui_scale_round_trips_byte_for_byte() {
    let json =
        r#"{"mode":"anchored","reference":{"width":2560,"height":1440},"anchor":"bottom_center"}"#;
    let geometry: RoiGeometry = serde_json::from_str(json).expect("an old geometry parses");
    let RoiGeometry::Anchored { ui_scale, .. } = geometry else {
        panic!("the geometry is anchored");
    };
    assert_eq!(ui_scale, None, "a missing field stays unset, not defaulted");
    assert_eq!(serde_json::to_string(&geometry).expect("serializes"), json);
}

#[test]
fn ui_scale_is_written_only_when_set_and_read_back() {
    for (scale, text) in [
        (UiScale::Fixed, "fixed"),
        (UiScale::WithResolution, "with_resolution"),
    ] {
        let json = format!(
            r#"{{"mode":"anchored","reference":{{"width":1920,"height":1080}},"ui_scale":"{text}"}}"#
        );
        let geometry: RoiGeometry = serde_json::from_str(&json).expect("ui_scale parses");
        assert!(matches!(
            geometry,
            RoiGeometry::Anchored { ui_scale: Some(s), .. } if s == scale
        ));
        assert_eq!(serde_json::to_string(&geometry).expect("serializes"), json);
    }
}

#[test]
fn an_unknown_ui_scale_is_rejected_with_the_value_named() {
    let json = r#"{"mode":"anchored","reference":{"width":1920,"height":1080},"ui_scale":"tiny"}"#;
    let error = serde_json::from_str::<RoiGeometry>(json)
        .expect_err("an unknown interface scale must not be silently ignored")
        .to_string();
    assert!(error.contains("tiny"), "the error names the value: {error}");
}
