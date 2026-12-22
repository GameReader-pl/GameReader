//! Speaker-label removal: the name a game prints next to a subtitle
//! (`Name: …`, `[Name] …`, a name on its own line above the dialogue, or a
//! name drawn in a colour the dialogue never uses).
//!
//! Every text rule here is a *proposal*. The OCR provider keeps the reading it
//! started from, and the session asks the pack which of the two it recognises
//! (`crate::resolve_speaker_strip`), so a rule that fires on real dialogue
//! cannot cost a subtitle.

mod bracket_prefix;
mod config;
mod label_name;
mod label_template;
mod name_line;
mod rules;

pub use bracket_prefix::strip_bracket_prefix;
pub use config::{
    SpeakerLabel, SpeakerLabelPattern, SpeakerLineColor, DEFAULT_LINE_COLOR_MIN_RATIO,
    MAX_CUSTOM_PATTERNS, MAX_CUSTOM_PATTERN_LEN, MAX_LINE_COLORS,
};
pub use label_template::{LabelTemplate, LabelTemplateError, NAME_PLACEHOLDER};
pub use name_line::is_name_line;
pub use rules::SpeakerLabelRules;
