//! Object layouts of the Visionaire Studio 3.7.1 x86 player.
//!
//! Visionaire games ship the engine's prebuilt player, so these are treated as shared by
//! every game on that engine version. They were verified on one game only (see the
//! A New Beginning plugin); a game whose code signatures match but whose text never
//! appears is the first sign that an offset here differs.

/// Game object: background speech list sentinel pointer (`std::list` at `game+0x5BC`).
/// The linked-text list at `game+0x5D8` owns UI labels and is deliberately never read.
pub(super) const GAME_BACKGROUND_SENTINEL: usize = 0x5D0;

/// `THText`: sentinel pointer of its `std::list` of `WString` lines.
pub(super) const TEXT_LINES_SENTINEL: usize = 0xD4;

/// MSVC `std::list` node: next pointer and value.
pub(super) const NODE_NEXT: usize = 0x00;
pub(super) const NODE_VALUE: usize = 0x08;

/// Ref-counted `WString`: UTF-16 unit count stored before the characters.
pub(super) const WSTRING_LENGTH: usize = 8;

/// Movie player (`VideoState`): four-slot subtitle ring of 40-byte records. Each record is
/// a `double` PTS followed by an embedded avcodec-54 `AVSubtitle` — the ring starts at the
/// PTS, not at the `AVSubtitle` eight bytes later.
pub(super) const SUBTITLE_RECORDS: usize = 0x1BBE08;
pub(super) const SUBTITLE_RECORD_SIZE: usize = 40;
pub(super) const SUBTITLE_COUNT: usize = 0x1BBEA8;
pub(super) const SUBTITLE_READ_INDEX: usize = 0x1BBEAC;
pub(super) const PLAYER_DISPLAY_GATE: usize = 0x1BBDE4;

/// Subtitle record (from its PTS): `start_display_time`, `num_rects`, `rects`.
pub(super) const RECORD_START_MS: usize = 0x0C;
pub(super) const RECORD_RECT_COUNT: usize = 0x14;
pub(super) const RECORD_RECTS: usize = 0x18;

/// avcodec-54 `AVSubtitleRect`: plain UTF-8 `text` and `ass` event pointers.
pub(super) const RECT_TEXT: usize = 0x58;
pub(super) const RECT_ASS: usize = 0x5C;

/// Movie player: four-slot video frame ring of 56-byte records (PTS `double` first).
pub(super) const VIDEO_FRAMES: usize = 0x1BBF48;
pub(super) const VIDEO_FRAME_SIZE: usize = 56;
pub(super) const VIDEO_READ_INDEX: usize = 0x1BC02C;
pub(super) const FRAME_DISPLAY: usize = 0x14;

/// The subtitle and video rings both hold four entries.
pub(super) const RING_SLOTS: usize = 4;

pub(super) const MAX_TEXT_LINES: usize = 64;
pub(super) const MAX_BACKGROUND_TEXTS: usize = 4096;
pub(super) const MAX_WSTRING_UNITS: u32 = 4096;
pub(super) const MAX_CUE_BYTES: usize = 65536;
pub(super) const MAX_CUE_RECTS: u32 = 256;
