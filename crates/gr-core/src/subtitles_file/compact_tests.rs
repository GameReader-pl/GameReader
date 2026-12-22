use serde_json::json;

use super::{Index, SubtitlesFile};

#[test]
fn the_255th_character_is_searchable_and_the_256th_selects_unicode() {
    for count in [255, 256] {
        let text: String = ('一'..).take(count).collect();
        let file = SubtitlesFile::parse(json!({
            "entries": [{"id":"all", "text":text}]
        }))
        .unwrap();
        assert_eq!(matches!(file.index, Index::Compact(..)), count == 255);
        assert_eq!(file.find_by_text(&text).unwrap().id.as_str(), "all");
        assert_eq!(file.into_parts().1, [text]);
    }
}

#[test]
fn wide_rows_score_long_truncated_prefixes_and_raw_punctuation() {
    let text: String = ('一'..).take(256).collect();
    let file = SubtitlesFile::parse(json!({"entries":[
        {"id":"plain", "text":text},
        {"id":"quote", "text":format!("„{text}”")}
    ]}))
    .unwrap();
    let quote = file.find_by_text(&format!("\"{text}\"")).unwrap();
    assert_eq!(quote.id.as_str(), "quote");
    // One wrong letter, which is all a single word may have.
    let rest: String = text.chars().skip(1).collect();
    let (score, prefix) = file
        .find_starts_with_best(&format!("x{rest} tail"), 0.85)
        .unwrap();
    assert_eq!(prefix.id.as_str(), "plain");
    assert_eq!(score, 255.0 / 256.0);
}

#[test]
fn localized_rows_round_trip_in_pack_order_including_empty_normalizations() {
    let source = json!({"entries":[
        {"id":"long", "text_en":"Long", "text_PL":"Długi 𠀀 napis!"},
        {"id":"empty", "text":"!?"},
        {"id":"short", "text":"ŻÓŁW"}
    ]})
    .to_string();
    let (entries, normalized) =
        SubtitlesFile::read_index_parts(source.as_bytes(), Some("pl")).unwrap();
    assert_eq!(normalized, ["długi 𠀀 napis", "", "żółw"]);
    assert_eq!(entries[0].languages(), ["en", "pl"]);
    assert_eq!(entries[0].text_for(Some("en")), "Long");
    let file = SubtitlesFile::from_indexed(entries.clone(), normalized.clone());
    assert_eq!(
        file.find_by_text("Długi 𠀀 napis").unwrap().text,
        "Długi 𠀀 napis!"
    );
    assert_eq!(file.into_parts(), (entries, normalized));
}

#[test]
fn both_alphabets_agree_on_scores_rivals_and_punctuation_ties() {
    let mut source = json!({"entries":[
        {"id":"long", "text":"Dzisiaj wracam do domu z miasta."},
        {"id":"reply", "text":"Dzisiaj wracam do domu."},
        {"id":"question", "text":"Dzisiaj wracam do domu?"},
        {"id":"short", "text":"Dom!"}
    ]});
    let compact = SubtitlesFile::parse(source.clone()).unwrap();
    let extra: String = ('一'..).take(256).collect();
    source["entries"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"extra","text":extra}));
    let wide = SubtitlesFile::parse(source).unwrap();
    assert!(matches!(compact.index, Index::Compact(..)));
    assert!(matches!(wide.index, Index::Unicode(..)));

    for query in [
        "Dzisiaj wracam do domu?",
        "Dzisiaj wracÆm do domu",
        "wracam do domu z miasta",
        "wracam do domü z miasta",
        "Dzisiaj wracam",
        "Dom",
        "ÆØÆØÆØÆØÆØÆØ",
    ] {
        assert_eq!(compact.find_by_text(query), wide.find_by_text(query));
        assert_eq!(
            compact.find_by_text_fuzzy_with_score(query, 0.85),
            wide.find_by_text_fuzzy_with_score(query, 0.85)
        );
        assert_eq!(
            compact.find_starts_with_best(query, 0.85),
            wide.find_starts_with_best(query, 0.85)
        );
        assert_eq!(
            compact.find_prefix_best(query, 0.85, 0.75),
            wide.find_prefix_best(query, 0.85, 0.75)
        );
    }
    let (best, rival) = compact
        .find_prefix_best("Dzisiaj wracam", 0.85, 0.75)
        .unwrap();
    assert_eq!((best.index, rival.unwrap().index), (0, 1));
    assert_eq!(
        compact
            .find_by_text("Dzisiaj wracam do domu?")
            .unwrap()
            .id
            .as_str(),
        "question"
    );
}

#[test]
fn an_equal_score_keeps_the_earlier_pack_entry_even_when_scanned_last() {
    let file = SubtitlesFile::parse(json!({"entries": [
        {"id":"long", "text":"abx cdx efx ghix"},
        {"id":"short", "text":"a c e ghi"}
    ]}))
    .unwrap();
    let (score, entry) = file
        .find_by_text_fuzzy_with_score("ab cd ef ghi", 0.8)
        .unwrap();
    assert_eq!(score, 1.0 - 4.0 / 28.0);
    assert_eq!(entry.id.as_str(), "long");
}

#[test]
fn parallel_sort_keeps_the_first_original_row_of_a_duplicate_group() {
    let entries: Vec<_> = (0..17_000)
        .map(|i| json!({"id":i.to_string(), "text":format!("row {}", i%521)}))
        .collect();
    let file = SubtitlesFile::parse(json!({"entries": entries})).unwrap();
    for i in [0, 7, 42, 456, 520] {
        let (_, entry) = file
            .find_starts_with_best(&format!("row {i}"), 0.85)
            .unwrap();
        assert_eq!(entry.id.as_str(), i.to_string());
    }
}
