//! Engine-state tests over synthetic player memory served by the mock host.

use gr_hook_abi::LogLevel;

use super::build::{SiteRvas, Vis3Build};
use super::capture::Capture;
use super::layout::*;
use super::movie::MovieQueue;
use super::owners::{SpeechOwner, SpeechOwners};
use super::resolve::resolve_build;
use super::std_list::{walk, ListError};
use super::text::read_text;
use super::{ass, signatures as sig};
use crate::test_support::mock_host;
use crate::PluginHost;

/// Little-endian scratch memory mapped at `base`.
struct Image {
    base: usize,
    bytes: Vec<u8>,
}

impl Image {
    fn new(base: usize, len: usize) -> Self {
        Self {
            base,
            bytes: vec![0; len],
        }
    }

    fn put(&mut self, addr: usize, data: &[u8]) {
        let at = addr - self.base;
        self.bytes[at..at + data.len()].copy_from_slice(data);
    }

    fn u32(&mut self, addr: usize, value: usize) {
        self.put(addr, &(value as u32).to_le_bytes());
    }

    fn f64(&mut self, addr: usize, value: f64) {
        self.put(addr, &value.to_le_bytes());
    }

    /// A `WString` whose characters start at `chars`.
    fn wstring(&mut self, chars: usize, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        self.u32(chars - WSTRING_LENGTH, units.len());
        let bytes: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        self.put(chars, &bytes);
    }

    /// A circular list at `sentinel` whose nodes are placed from `nodes`, 12 bytes apart.
    fn list(&mut self, sentinel: usize, nodes: usize, values: &[usize]) {
        let addresses: Vec<usize> = (0..values.len()).map(|i| nodes + i * 12).collect();
        let mut previous = sentinel;
        for (&node, &value) in addresses.iter().zip(values) {
            self.u32(previous + NODE_NEXT, node);
            self.u32(node + NODE_VALUE, value);
            previous = node;
        }
        self.u32(previous + NODE_NEXT, sentinel);
    }
}

fn leaked_host() -> (
    &'static PluginHost,
    std::sync::Arc<crate::test_support::MockState>,
) {
    let (host, state) = mock_host();
    (Box::leak(Box::new(host)), state)
}

const MEMORY: usize = 0x10_0000;

/// A text object at `text` with `lines`, its list nodes and strings placed after it.
fn put_text(image: &mut Image, text: usize, lines: &[&str]) {
    let sentinel = text + 0x200;
    image.u32(text + TEXT_LINES_SENTINEL, sentinel);
    let strings: Vec<usize> = (0..lines.len()).map(|i| text + 0x400 + i * 0x100).collect();
    for (&chars, line) in strings.iter().zip(lines) {
        if !line.is_empty() {
            image.wstring(chars, line);
        }
    }
    image.list(sentinel, text + 0x210, &strings);
}

#[test]
fn ass_events_convert_like_the_player() {
    let raw = "Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\i1}Hi\\Nthere\\hyou\\q!\r\n\
               Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi";
    assert_eq!(ass::to_plain(raw).as_deref(), Some("Hi\nthere you!\nHi"));
    assert_eq!(ass::to_plain("Dialogue: 0,1,2"), None);
    assert_eq!(ass::to_plain("no events"), None);
    assert_eq!(
        ass::to_plain("Dialogue: 0,0,0,0,0,0,0,0,0,{a{b}c}x{y}z").as_deref(),
        Some("xz")
    );
}

#[test]
fn text_lines_are_read_in_order_and_empty_lines_skipped() {
    let (host, state) = leaked_host();
    let mut image = Image::new(MEMORY, 0x2000);
    put_text(&mut image, MEMORY, &["Zegarek?", "", "Tak."]);
    state.map(image.base, image.bytes);
    assert_eq!(read_text(host, MEMORY).as_deref(), Some("Zegarek?\nTak."));
}

#[test]
fn empty_or_missing_text_reads_nothing() {
    let (host, state) = leaked_host();
    let mut image = Image::new(MEMORY, 0x2000);
    put_text(&mut image, MEMORY, &[]);
    state.map(image.base, image.bytes);
    assert_eq!(read_text(host, MEMORY), None);
    assert_eq!(read_text(host, 0x50), None);
}

#[test]
fn list_walk_reports_corruption() {
    let (host, state) = leaked_host();
    let mut image = Image::new(MEMORY, 0x1000);
    image.list(MEMORY, MEMORY + 0x100, &[1, 2, 3]);
    // A second list whose only node points at itself.
    image.u32(MEMORY + 0x400 + NODE_NEXT, MEMORY + 0x500);
    image.u32(MEMORY + 0x500 + NODE_NEXT, MEMORY + 0x500);
    image.u32(MEMORY + 0x500 + NODE_VALUE, 7);
    state.map(image.base, image.bytes);

    assert_eq!(walk(host, MEMORY, 8).values, vec![1, 2, 3]);
    assert_eq!(walk(host, MEMORY, 2).error, Some(ListError::TooLong));
    let looped = walk(host, MEMORY + 0x400, 8);
    assert_eq!(
        (looped.values, looped.error),
        (vec![7], Some(ListError::SelfLoop))
    );
    assert_eq!(walk(host, 0x50, 8).error, Some(ListError::Unreadable));
}

const GAME: usize = MEMORY + 0x1000;
const SINGLETON: usize = MEMORY;
const SLOT: usize = 0x5B8;

fn owners() -> SpeechOwners {
    SpeechOwners {
        game_singleton: SINGLETON,
        foreground_slot: SLOT,
    }
}

#[test]
fn speech_owners_are_the_foreground_slot_and_background_list() {
    let (host, state) = leaked_host();
    let mut image = Image::new(MEMORY, 0x4000);
    image.u32(SINGLETON, GAME);
    image.u32(GAME + SLOT, 0xF00D);
    image.u32(GAME + GAME_BACKGROUND_SENTINEL, MEMORY + 0x2000);
    image.list(MEMORY + 0x2000, MEMORY + 0x2100, &[0xB0, 0xB1]);
    state.map(image.base, image.bytes);

    let owners = owners();
    assert_eq!(
        owners.owner_of(host, 0xF00D),
        Ok(Some(SpeechOwner::Foreground))
    );
    assert_eq!(
        owners.owner_of(host, 0xB1),
        Ok(Some(SpeechOwner::Background))
    );
    assert_eq!(owners.owner_of(host, 0x1234), Ok(None));
    assert_eq!(owners.foreground_text(host, GAME), Some(0xF00D));
}

#[test]
fn no_game_means_no_owner() {
    let (host, state) = leaked_host();
    state.map(MEMORY, vec![0; 16]);
    assert_eq!(owners().owner_of(host, 0xF00D), Ok(None));
}

const PLAYER: usize = 0x40_0000;
const HANDLER: usize = 0x30_0000;

fn record(slot: usize) -> usize {
    PLAYER + SUBTITLE_RECORDS + SUBTITLE_RECORD_SIZE * slot
}

/// A player with one plain and one ASS rectangle in subtitle slot 1, due at 1.5 s.
fn movie_player(display: bool) -> Image {
    let mut image = Image::new(PLAYER, 0x1C_1000);
    let rec = record(1);
    image.f64(rec, 1.0);
    image.u32(rec + RECORD_START_MS, 500);
    image.u32(rec + RECORD_RECT_COUNT, 3);
    let rects = PLAYER + 0x1C_0000;
    image.u32(rec + RECORD_RECTS, rects);
    for (i, rect) in [rects + 0x100, rects + 0x200, rects + 0x300]
        .into_iter()
        .enumerate()
    {
        image.u32(rects + i * 4, rect);
    }
    image.u32(rects + 0x100 + RECT_TEXT, rects + 0x800);
    image.put(rects + 0x800, b"Patrzysz na zegarek?\0");
    image.u32(rects + 0x200 + RECT_ASS, rects + 0x900);
    image.put(rects + 0x900, b"Dialogue: 0,0,0,Default,,0,0,0,,Nie.\0");
    // The third rectangle carries no text.

    image.u32(PLAYER + VIDEO_READ_INDEX, 2);
    let frame = PLAYER + VIDEO_FRAMES + VIDEO_FRAME_SIZE * 2;
    image.f64(frame, 2.0);
    image.u32(frame + FRAME_DISPLAY, usize::from(display));
    image.u32(PLAYER + PLAYER_DISPLAY_GATE, 1);
    image.u32(PLAYER + SUBTITLE_COUNT, 1);
    image.u32(PLAYER + SUBTITLE_READ_INDEX, 1);
    image
}

fn map_movie(state: &crate::test_support::MockState, image: Image) {
    state.map(image.base, image.bytes);
    state.map(HANDLER, 1u32.to_le_bytes().to_vec());
}

#[test]
fn a_publication_is_emitted_once_when_displayed() {
    let (host, state) = leaked_host();
    map_movie(&state, movie_player(true));
    let mut queue = MovieQueue::new();

    assert_eq!(queue.take_displayed(host, PLAYER, HANDLER), Ok(None));
    queue.publish(host, PLAYER, record(1)).unwrap();
    let cues = vec!["Patrzysz na zegarek?".to_owned(), "Nie.".to_owned()];
    assert_eq!(
        queue.take_displayed(host, PLAYER, HANDLER),
        Ok(Some(cues.clone()))
    );
    // Later frames render the same packet but have nothing left to take.
    assert_eq!(queue.take_displayed(host, PLAYER, HANDLER), Ok(None));
    // An identical new publication is a new event.
    queue.publish(host, PLAYER, record(1)).unwrap();
    assert_eq!(queue.take_displayed(host, PLAYER, HANDLER), Ok(Some(cues)));
}

#[test]
fn a_closed_display_gate_keeps_the_packet_pending() {
    let (host, state) = leaked_host();
    map_movie(&state, movie_player(false));
    let mut queue = MovieQueue::new();
    queue.publish(host, PLAYER, record(1)).unwrap();
    assert_eq!(queue.take_displayed(host, PLAYER, HANDLER), Ok(None));
    assert_eq!(queue.take_displayed(host, PLAYER + 8, HANDLER), Ok(None));
}

#[test]
fn records_outside_the_ring_are_rejected() {
    let (host, state) = leaked_host();
    map_movie(&state, movie_player(true));
    let mut queue = MovieQueue::new();
    assert!(queue.publish(host, PLAYER, record(1) + 4).is_err());
    assert!(queue.publish(host, PLAYER, record(4)).is_err());
    assert!(queue.publish(host, PLAYER, PLAYER).is_err());
}

#[test]
fn capture_emits_the_surviving_foreground_text() {
    let (host, state) = leaked_host();
    let mut image = Image::new(MEMORY, 0x4000);
    image.u32(GAME + SLOT, MEMORY + 0x2000);
    put_text(&mut image, MEMORY + 0x2000, &["Oslo."]);
    state.map(image.base, image.bytes);

    let capture = Capture::new(host, owners(), HANDLER);
    capture.on_show_returned(GAME);
    capture.on_show_returned(MEMORY + 0x3000); // rejected: the slot was cleared
    capture.emit_movie(vec!["a".into(), "a".into()]);
    let emitted: Vec<String> = state
        .emitted
        .lock()
        .unwrap()
        .iter()
        .map(|e| e.0.clone())
        .collect();
    assert_eq!(emitted, ["Oslo.", "a", "a"]);
}

#[test]
fn persistent_movie_faults_are_logged_once() {
    let (host, state) = leaked_host();
    let capture = Capture::new(host, owners(), HANDLER);
    capture.publish_movie(PLAYER, PLAYER);
    capture.publish_movie(PLAYER, PLAYER);
    let warnings = state
        .logs
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.0 == LogLevel::Warn)
        .count();
    assert_eq!(warnings, 1);
}

const MODULE: usize = 0x50_0000;

fn build() -> Vis3Build {
    Vis3Build {
        module: "game.exe",
        sites: SiteRvas {
            foreground_slot_context: 0x100,
            show_text: 0x200,
            update_text: 0x300,
            construct_text: 0x400,
            background_construct_call: 0x500,
            movie_selector: 0x600,
            movie_publish: 0x700,
        },
        game_singleton_rva: 0x900,
        subtitle_handler_rva: 0x904,
    }
}

/// Signature bytes with every wildcard replaced by `fill`.
fn concrete(signature: &str, fill: u8) -> Vec<u8> {
    signature
        .split_whitespace()
        .map(|token| u8::from_str_radix(token, 16).unwrap_or(fill))
        .collect()
}

fn player_module() -> Image {
    let mut image = Image::new(MODULE, 0x1000);
    image.put(MODULE + 0x100, &concrete(sig::FOREGROUND_SLOT_CONTEXT, 0));
    image.u32(MODULE + 0x100 + sig::FOREGROUND_SLOT_OPERAND, SLOT);
    image.put(MODULE + 0x200, &concrete(sig::SHOW_TEXT, 0));
    image.put(MODULE + 0x300, &concrete(sig::UPDATE_TEXT, 0));
    image.put(MODULE + 0x400, &concrete(sig::CONSTRUCT_TEXT, 0));
    image.put(MODULE + 0x500, &concrete(sig::BACKGROUND_CONSTRUCT_CALL, 0));
    image.u32(MODULE + 0x501, (0x400usize).wrapping_sub(0x505));
    image.put(MODULE + 0x600, &concrete(sig::MOVIE_SELECTOR, 0));
    image.put(MODULE + 0x700, &concrete(sig::MOVIE_PUBLISH, 0));
    image
}

#[test]
fn a_build_resolves_at_its_validated_rvas() {
    let (host, state) = leaked_host();
    state
        .modules
        .lock()
        .unwrap()
        .insert("game.exe".into(), MODULE);
    let image = player_module();
    state.map(image.base, image.bytes);

    let sites = resolve_build(host, &build()).unwrap();
    assert_eq!(sites.show_text, MODULE + 0x200);
    assert_eq!(sites.background_return, MODULE + 0x505);
    assert_eq!(sites.publish_return, MODULE + 0x700 + 12);
    assert_eq!(sites.owners.foreground_slot, SLOT);
    assert_eq!(sites.owners.game_singleton, MODULE + 0x900);
    assert_eq!(sites.subtitle_handler, MODULE + 0x904);
}

#[test]
fn moved_code_needs_a_unique_signature_match() {
    let (host, state) = leaked_host();
    state
        .modules
        .lock()
        .unwrap()
        .insert("game.exe".into(), MODULE);
    let mut image = player_module();
    image.put(MODULE + 0x200, &[0xCC; 4]);
    state.map(image.base, image.bytes);

    *state.aob_matches.lock().unwrap() = vec![MODULE + 0x200, MODULE + 0x800];
    let error = resolve_build(host, &build()).unwrap_err().to_string();
    assert!(
        error.contains("CCCCCCCC") && error.contains("2 time(s)"),
        "{error}"
    );

    *state.aob_matches.lock().unwrap() = vec![MODULE + 0x800];
    assert_eq!(
        resolve_build(host, &build()).unwrap().show_text,
        MODULE + 0x800
    );
}

#[test]
fn a_constructor_call_must_target_the_constructor() {
    let (host, state) = leaked_host();
    state
        .modules
        .lock()
        .unwrap()
        .insert("game.exe".into(), MODULE);
    let mut image = player_module();
    image.u32(MODULE + 0x501, 0);
    state.map(image.base, image.bytes);
    assert!(resolve_build(host, &build()).is_err());
}

#[test]
fn a_missing_module_is_not_found() {
    let (host, _state) = leaked_host();
    assert!(resolve_build(host, &build()).is_err());
}
