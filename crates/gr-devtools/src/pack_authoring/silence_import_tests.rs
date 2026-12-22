use super::clips::{import_pack_clips, ClipImportItem};
use std::fs;

fn spoken_clip() -> Vec<f32> {
    let speech: Vec<_> = (0..24_000).map(|i| (i as f32 * 0.08).sin() * 0.2).collect();
    [
        vec![0.; 48_000],
        speech.clone(),
        vec![0.; 48_000],
        speech,
        vec![0.; 48_000],
    ]
    .concat()
}

#[test]
fn opus_copy_is_lossless_and_opt_in_processing_shortens_a_playable_clip() {
    let pack = tempfile::tempdir().unwrap();
    let source = pack.path().join("original.opus");
    let original = gr_opus::ClipEncoder::new()
        .unwrap()
        .encode_clip(&spoken_clip())
        .unwrap();
    fs::write(&source, &original).unwrap();
    let mut item = ClipImportItem {
        source: source.to_string_lossy().into_owned(),
        id: "line".into(),
        trim_silence: false,
    };
    let first = import_pack_clips(pack.path(), &[item.clone()], &|_, _| {}).unwrap();
    assert!(first.outcomes[0].ok);
    let dest = pack.path().join("audio/line.opus");
    assert_eq!(fs::read(&dest).unwrap(), original);

    // Reprocess the file already inside the pack, safely replacing itself.
    item.source = dest.to_string_lossy().into_owned();
    item.trim_silence = true;
    let trimmed = import_pack_clips(pack.path(), &[item], &|_, _| {}).unwrap();
    assert!(trimmed.outcomes[0].ok, "{:?}", trimmed.outcomes);
    let pcm = gr_opus::decode_clip(&fs::read(&dest).unwrap()).unwrap();
    assert!(
        pcm.len() > 48_000 && pcm.len() < 72_000,
        "speech is kept, silence shortened: {}",
        pcm.len()
    );
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read_dir(pack.path().join("audio")).unwrap().count(), 1);
}

#[test]
fn silent_or_corrupt_sources_do_not_replace_a_working_clip() {
    let pack = tempfile::tempdir().unwrap();
    fs::create_dir(pack.path().join("audio")).unwrap();
    let dest = pack.path().join("audio/line.opus");
    fs::write(&dest, b"existing clip").unwrap();
    let source = pack.path().join("silent.opus");
    fs::write(
        &source,
        gr_opus::ClipEncoder::new()
            .unwrap()
            .encode_clip(&vec![0.; 48_000])
            .unwrap(),
    )
    .unwrap();
    let item = ClipImportItem {
        source: source.to_string_lossy().into_owned(),
        id: "line".into(),
        trim_silence: true,
    };
    let result = import_pack_clips(pack.path(), std::slice::from_ref(&item), &|_, _| {}).unwrap();
    assert!(!result.outcomes[0].ok);
    assert_eq!(fs::read(&dest).unwrap(), b"existing clip");
    fs::write(&source, b"broken").unwrap();
    assert!(
        !import_pack_clips(pack.path(), &[item], &|_, _| {})
            .unwrap()
            .outcomes[0]
            .ok
    );
    assert_eq!(fs::read(&dest).unwrap(), b"existing clip");
}

/// The wizard's "pack already imported, tick Usuń ciszę, leave the stage" path:
/// the only source is the pack's own `audio/` folder, so every clip is read
/// from and written back to the same path. `import_pack_clips` writes through
/// a `.part` sibling, so this must succeed without corrupting the clip and
/// without the source being its own destination truncating it.
#[test]
fn reprocessing_a_clip_from_the_pack_audio_folder_is_safe_in_place() {
    let pack = tempfile::tempdir().unwrap();
    let audio = pack.path().join("audio");
    fs::create_dir(&audio).unwrap();
    let dest = audio.join("line.opus");
    let original = gr_opus::ClipEncoder::new()
        .unwrap()
        .encode_clip(&spoken_clip())
        .unwrap();
    fs::write(&dest, &original).unwrap();

    let item = ClipImportItem {
        source: dest.to_string_lossy().into_owned(),
        id: "line".into(),
        trim_silence: true,
    };
    let result = import_pack_clips(pack.path(), &[item], &|_, _| {}).unwrap();
    assert!(result.outcomes[0].ok, "{:?}", result.outcomes);

    let pcm = gr_opus::decode_clip(&fs::read(&dest).unwrap()).unwrap();
    assert!(
        pcm.len() > 48_000 && pcm.len() < 72_000,
        "silence shortened in place: {}",
        pcm.len()
    );
    // Exactly one clip: the `.part` staging file must not survive.
    assert_eq!(fs::read_dir(&audio).unwrap().count(), 1);
}
