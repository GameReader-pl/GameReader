use super::*;
use crate::pack_index::SidecarIndex;

fn audio(id: &str, data_start: u64) -> AudioRecord {
    AudioRecord {
        id: id.into(),
        location: ClipLocation {
            data_start,
            compressed_size: 77,
            compression: ClipCompression::Stored,
        },
    }
}

fn rows() -> Vec<SubtitleRecord<String>> {
    ["z", "missing", "a", "z"]
        .into_iter()
        .map(|id| SubtitleRecord {
            id: id.into(),
            text: id.into(),
            normalized: id.into(),
        })
        .collect()
}

#[test]
fn lookup_preserves_sparse_audio_duplicate_ids_and_large_offsets() {
    let subtitles = rows();
    let large = u64::from(u32::MAX) + 99;
    let audio = ClipTable::build(
        &subtitles,
        vec![
            audio("z", 10),
            audio("x", 20),
            audio("a", large),
            audio("z", 30),
        ],
    )
    .unwrap();
    let index = SidecarIndex {
        language: None,
        subtitles,
        audio,
    };
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("subtitles.gri");
    index.write(&path).unwrap();
    let (file, table) = SidecarIndex::read(&path, None).unwrap().unwrap();
    let offset = |id| {
        table
            .get(&file.entries, &SubtitleId::new(id))
            .map(|l| l.data_start)
    };
    assert_eq!(table.len(), 3);
    assert_eq!(offset("a"), Some(large));
    assert_eq!(offset("x"), Some(20));
    assert_eq!(offset("z"), Some(30));
    assert_eq!(offset("missing"), None);
    assert_eq!(offset("unknown"), None);
}

#[test]
fn invalid_keys_sort_order_and_truncated_columns_are_rejected() {
    let rows = rows();
    let mut table = ClipTable::build(&rows, vec![audio("z", 10), audio("a", 20)]).unwrap();
    assert!(table.valid(&rows));
    table.keys.swap(0, 1);
    assert!(!table.valid(&rows));
    table.keys.swap(0, 1);
    let first = table.keys[0];
    table.keys[0] = u32::MAX;
    assert!(!table.valid(&rows));
    table.keys[0] = first;
    table.methods = Box::default();
    assert!(!table.valid(&rows));
}
