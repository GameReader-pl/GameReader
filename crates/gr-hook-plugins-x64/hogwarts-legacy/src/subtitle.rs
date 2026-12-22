//! Hogwarts Legacy subtitle extraction: the FString parameter read and the game's
//! subtitle text filters. Ported from the vuxify reference
//! (`vuxhook-dll-x64/src/games/hogwarts_legacy/mod.rs`).

/// Read the FString at `base`: a data pointer at +0x00 and the element count
/// (including the NUL terminator) at +0x08.
///
/// `base` points into the live ProcessEvent parms buffer, so the header reads stay
/// within game-guaranteed memory; the length is sanity-bounded before the character
/// slice is formed.
#[cfg(windows)]
pub(super) unsafe fn read_fstring(base: *const u8) -> Option<String> {
    let str_data_ptr = unsafe { core::ptr::read_volatile(base as *const *const u16) };
    if str_data_ptr.is_null() {
        return None;
    }
    let str_len = unsafe { core::ptr::read_unaligned(base.add(0x08) as *const u32) } as usize;
    if str_len <= 1 || str_len > 4096 {
        return None;
    }

    let slice = unsafe { core::slice::from_raw_parts(str_data_ptr, str_len - 1) };
    let text = String::from_utf16_lossy(slice);
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

/// `(Footsteps)` / `[gasps]`-style sound-effect captions.
fn is_sound_effect(text: &str) -> bool {
    let trimmed = text.trim();
    (trimmed.starts_with('(') && trimmed.ends_with(')'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
}

/// Italic-only lines are incantation spell names, not dialogue.
fn is_spell_only(text: &str) -> bool {
    text.strip_prefix("<i>")
        .and_then(|value| value.strip_suffix("</i>"))
        .map(|value| !value.is_empty() && !value.contains('<'))
        .unwrap_or(false)
}

/// Clean a raw subtitle: strip the `<Name_Text>Speaker:</>` prefix, then drop
/// sound-effect and spell-only lines.
pub(super) fn process_subtitle(raw: &str) -> Option<String> {
    let mut text = raw.trim().to_string();
    if let Some(prefixed) = text.strip_prefix("<Name_Text>") {
        if let Some(end_index) = prefixed.find("</>") {
            text = prefixed[end_index + 3..].trim().to_string();
        }
    }

    if text.is_empty() || is_sound_effect(&text) || is_spell_only(&text) {
        return None;
    }

    Some(text)
}

#[cfg(test)]
mod tests {
    use super::process_subtitle;

    #[test]
    fn strips_name_prefix() {
        let input = "<Name_Text>Professor Fig:</> We need to go.";
        assert_eq!(process_subtitle(input).as_deref(), Some("We need to go."));
    }

    #[test]
    fn drops_sound_effects() {
        assert_eq!(process_subtitle("(Footsteps)"), None);
        assert_eq!(process_subtitle("[Footsteps]"), None);
    }

    #[test]
    fn drops_spell_only_lines() {
        assert_eq!(process_subtitle("<i>Accio!</i>"), None);
    }
}
