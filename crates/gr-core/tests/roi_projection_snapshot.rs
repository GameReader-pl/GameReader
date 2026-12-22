//! Golden snapshot of how every preset in the repository projects onto the
//! capture at common resolutions. Recorded before `RoiGeometry` gained
//! `ui_scale`, so a preset that never sets it must keep capturing exactly the
//! same pixels.
//!
//! Re-record only after an understood geometry change:
//! `GR_RECORD_ROI_SNAPSHOT=1 cargo test -p gr-core --test roi_projection_snapshot`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use gr_core::{Preset, ReferenceFrame, RoiAnchor, RoiGeometry, RoiRect, RoiSpec};

const RESOLUTIONS: [(u32, u32); 8] = [
    (800, 600),
    (1280, 720),
    (1920, 1080),
    (2560, 1080),
    (2560, 1440),
    (3440, 1440),
    (3840, 2160),
    (5120, 1440),
];

const PRESET_FILES: [&str; 6] = [
    "tweaks/broken-sword-shadow-of-the-templars-reforged/preset.json",
    "tweaks/call-of-duty-2/preset.json",
    "tweaks/gta3de/preset.json",
    "tweaks/mafia-2/preset.json",
    "tweaks/metro-exodus/preset.json",
    "crates/gr-ocr-engine/tests/fixtures/validation-en/preset.json",
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn snapshot_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/roi_projection_snapshot.json")
}

/// Synthetic specs covering what the repository presets do not: `Stretch`,
/// every anchor, and a box near each edge.
fn synthetic_specs() -> Vec<(String, RoiSpec)> {
    let rects = [
        (
            "bottom-band",
            RoiRect {
                x: 0.2,
                y: 0.78,
                width: 0.6,
                height: 0.17,
            },
        ),
        (
            "top-left-box",
            RoiRect {
                x: 0.02,
                y: 0.03,
                width: 0.31,
                height: 0.12,
            },
        ),
        (
            "right-edge",
            RoiRect {
                x: 0.81,
                y: 0.4,
                width: 0.19,
                height: 0.2,
            },
        ),
    ];
    let anchors = [
        RoiAnchor::TopLeft,
        RoiAnchor::TopCenter,
        RoiAnchor::TopRight,
        RoiAnchor::CenterLeft,
        RoiAnchor::Center,
        RoiAnchor::CenterRight,
        RoiAnchor::BottomLeft,
        RoiAnchor::BottomCenter,
        RoiAnchor::BottomRight,
    ];
    let mut specs = Vec::new();
    for (name, rect) in rects {
        specs.push((
            format!("synthetic/{name}/stretch"),
            RoiSpec {
                rect: rect.clone(),
                geometry: RoiGeometry::Stretch,
            },
        ));
        specs.push((
            format!("synthetic/{name}/anchored-inferred"),
            RoiSpec {
                rect: rect.clone(),
                geometry: serde_json::from_str(
                    r#"{"mode":"anchored","reference":{"width":1920,"height":1080}}"#,
                )
                .expect("an anchored geometry without an anchor is valid JSON"),
            },
        ));
        for anchor in anchors {
            let geometry: RoiGeometry = serde_json::from_value(serde_json::json!({
                "mode": "anchored",
                "reference": ReferenceFrame { width: 1920, height: 1080 },
                "anchor": anchor,
            }))
            .expect("an anchored geometry with an anchor is valid JSON");
            specs.push((
                format!("synthetic/{name}/anchored-{anchor:?}"),
                RoiSpec {
                    rect: rect.clone(),
                    geometry,
                },
            ));
        }
    }
    specs
}

fn repository_specs() -> Vec<(String, RoiSpec)> {
    let mut specs = Vec::new();
    for file in PRESET_FILES {
        let text = fs::read_to_string(repo_root().join(file))
            .unwrap_or_else(|error| panic!("{file} is tracked in the repository: {error}"));
        let preset: Preset =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{file} parses: {error}"));
        for roi in preset.rois {
            specs.push((
                format!("{file}#{}", roi.name),
                RoiSpec {
                    rect: roi.rect,
                    geometry: roi.geometry,
                },
            ));
        }
    }
    specs
}

/// `"WxH" -> [x, y, width, height]` per spec name.
fn project_all() -> BTreeMap<String, BTreeMap<String, [i64; 4]>> {
    let mut all = BTreeMap::new();
    for (name, spec) in repository_specs().into_iter().chain(synthetic_specs()) {
        let mut per_resolution = BTreeMap::new();
        for (width, height) in RESOLUTIONS {
            let px = spec.to_pixels(width, height);
            per_resolution.insert(
                format!("{width}x{height}"),
                [
                    i64::from(px.x),
                    i64::from(px.y),
                    i64::from(px.width),
                    i64::from(px.height),
                ],
            );
        }
        all.insert(name, per_resolution);
    }
    all
}

#[test]
fn every_preset_projects_exactly_as_recorded() {
    let actual = project_all();
    if std::env::var_os("GR_RECORD_ROI_SNAPSHOT").is_some() {
        let text = serde_json::to_string_pretty(&actual).expect("the snapshot serializes");
        fs::write(snapshot_path(), format!("{text}\n")).expect("the snapshot is writable");
        return;
    }
    let recorded: BTreeMap<String, BTreeMap<String, [i64; 4]>> = serde_json::from_str(
        &fs::read_to_string(snapshot_path()).expect("the recorded snapshot exists"),
    )
    .expect("the recorded snapshot parses");

    assert_eq!(
        recorded.keys().collect::<Vec<_>>(),
        actual.keys().collect::<Vec<_>>(),
        "the set of projected presets changed; re-record only after an understood change"
    );
    for (name, expected) in &recorded {
        assert_eq!(
            &actual[name], expected,
            "{name} now captures different pixels; presets without `ui_scale` must not move"
        );
    }
}
