//! Translate the app's persisted accelerator strings to the XDG shortcuts
//! trigger syntax used by the GlobalShortcuts portal.
//!
//! Persisted accelerators are Tauri/`global-hotkey` names (`PageUp`,
//! `Ctrl+Equal`, `CommandOrControl+Shift+Space`). The portal expects XKB
//! keysym names without the `XKB_KEY_` prefix and modifier names `CTRL`,
//! `ALT`, `SHIFT`, `NUM`, `LOGO` (`shortcuts-spec`). A binding the converter
//! cannot express is still shown in the portal dialog without a preferred
//! trigger; it is not a registration failure.

/// Converts one persisted accelerator to a portal `preferred_trigger`.
pub(crate) fn to_xdg_trigger(accelerator: &str) -> Result<String, String> {
    let mut modifiers = Vec::new();
    let mut key = None;
    for raw in accelerator.split('+') {
        let token = raw.trim();
        if token.is_empty() {
            return Err(format!("empty accelerator token in \"{accelerator}\""));
        }
        if let Some(modifier) = modifier_name(token) {
            if !modifiers.contains(&modifier) {
                modifiers.push(modifier);
            }
            continue;
        }
        if key.is_some() {
            return Err(format!(
                "more than one non-modifier key in \"{accelerator}\""
            ));
        }
        key = Some(
            key_name(token)
                .ok_or_else(|| format!("the desktop portal cannot express the key \"{token}\""))?,
        );
    }
    let key = key.ok_or_else(|| format!("no key in accelerator \"{accelerator}\""))?;
    modifiers.sort_by_key(|modifier| modifier_rank(modifier));
    let mut trigger = String::new();
    for modifier in modifiers {
        trigger.push_str(modifier);
        trigger.push('+');
    }
    trigger.push_str(key);
    Ok(trigger)
}

fn modifier_name(token: &str) -> Option<&'static str> {
    match token.to_ascii_uppercase().as_str() {
        "CTRL" | "CONTROL" | "COMMANDORCONTROL" | "COMMANDORCTRL" | "CMDORCTRL"
        | "CMDORCONTROL" => Some("CTRL"),
        "ALT" | "OPTION" => Some("ALT"),
        "SHIFT" => Some("SHIFT"),
        "SUPER" | "META" | "COMMAND" | "CMD" | "LOGO" => Some("LOGO"),
        "NUMLOCK" => Some("NUM"),
        _ => None,
    }
}

fn modifier_rank(modifier: &str) -> u8 {
    match modifier {
        "CTRL" => 0,
        "ALT" => 1,
        "SHIFT" => 2,
        "LOGO" => 3,
        "NUM" => 4,
        _ => u8::MAX,
    }
}

fn key_name(token: &str) -> Option<&'static str> {
    let upper = token.to_ascii_uppercase();
    let named = match upper.as_str() {
        "PAGEUP" | "PAGE_UP" => "Page_Up",
        "PAGEDOWN" | "PAGE_DOWN" => "Page_Down",
        "EQUAL" | "=" => "equal",
        "MINUS" | "-" => "minus",
        "COMMA" | "," => "comma",
        "PERIOD" | "." => "period",
        "SLASH" | "/" => "slash",
        "SEMICOLON" | ";" => "semicolon",
        "QUOTE" | "APOSTROPHE" | "'" => "apostrophe",
        "BACKQUOTE" | "GRAVE" | "`" => "grave",
        "BRACKETLEFT" | "[" => "bracketleft",
        "BRACKETRIGHT" | "]" => "bracketright",
        "BACKSLASH" | "\\" => "backslash",
        "SPACE" | " " => "space",
        "ENTER" | "RETURN" => "Return",
        "TAB" => "Tab",
        "BACKSPACE" => "BackSpace",
        "DELETE" => "Delete",
        "INSERT" => "Insert",
        "HOME" => "Home",
        "END" => "End",
        "ESCAPE" | "ESC" => "Escape",
        "CAPSLOCK" | "CAPS_LOCK" => "Caps_Lock",
        "NUMLOCK" | "NUM_LOCK" => "Num_Lock",
        "PRINTSCREEN" | "PRINT" => "Print",
        "SCROLLLOCK" | "SCROLL_LOCK" => "Scroll_Lock",
        "PAUSE" | "PAUSEBREAK" => "Pause",
        "ARROWUP" | "UP" => "Up",
        "ARROWDOWN" | "DOWN" => "Down",
        "ARROWLEFT" | "LEFT" => "Left",
        "ARROWRIGHT" | "RIGHT" => "Right",
        "AUDIOVOLUMEUP" | "VOLUMEUP" => "XF86AudioRaiseVolume",
        "AUDIOVOLUMEDOWN" | "VOLUMEDOWN" => "XF86AudioLowerVolume",
        "AUDIOVOLUMEMUTE" | "VOLUMEMUTE" | "AUDIOMUTE" => "XF86AudioMute",
        "MEDIAPLAY" => "XF86AudioPlay",
        "MEDIAPAUSE" => "XF86AudioPause",
        "MEDIAPLAYPAUSE" => "XF86AudioPlay",
        "MEDIASTOP" => "XF86AudioStop",
        "MEDIATRACKNEXT" => "XF86AudioNext",
        "MEDIATRACKPREV" | "MEDIATRACKPREVIOUS" => "XF86AudioPrev",
        "NUMPADADD" | "NUMADD" | "NUMPADPLUS" | "NUMPLUS" => "KP_Add",
        "NUMPADSUBTRACT" | "NUMSUBTRACT" => "KP_Subtract",
        "NUMPADMULTIPLY" | "NUMMULTIPLY" => "KP_Multiply",
        "NUMPADDIVIDE" | "NUMDIVIDE" => "KP_Divide",
        "NUMPADDECIMAL" | "NUMDECIMAL" => "KP_Decimal",
        "NUMPADEQUAL" | "NUMEQUAL" => "KP_Equal",
        "NUMPADENTER" | "NUMENTER" => "KP_Enter",
        _ => return key_name_fallback(&upper),
    };
    Some(named)
}

fn key_name_fallback(upper: &str) -> Option<&'static str> {
    let single = match upper {
        "A" => "a",
        "B" => "b",
        "C" => "c",
        "D" => "d",
        "E" => "e",
        "F" => "f",
        "G" => "g",
        "H" => "h",
        "I" => "i",
        "J" => "j",
        "K" => "k",
        "L" => "l",
        "M" => "m",
        "N" => "n",
        "O" => "o",
        "P" => "p",
        "Q" => "q",
        "R" => "r",
        "S" => "s",
        "T" => "t",
        "U" => "u",
        "V" => "v",
        "W" => "w",
        "X" => "x",
        "Y" => "y",
        "Z" => "z",
        "0" | "DIGIT0" => "0",
        "1" | "DIGIT1" => "1",
        "2" | "DIGIT2" => "2",
        "3" | "DIGIT3" => "3",
        "4" | "DIGIT4" => "4",
        "5" | "DIGIT5" => "5",
        "6" | "DIGIT6" => "6",
        "7" | "DIGIT7" => "7",
        "8" | "DIGIT8" => "8",
        "9" | "DIGIT9" => "9",
        "F1" => "F1",
        "F2" => "F2",
        "F3" => "F3",
        "F4" => "F4",
        "F5" => "F5",
        "F6" => "F6",
        "F7" => "F7",
        "F8" => "F8",
        "F9" => "F9",
        "F10" => "F10",
        "F11" => "F11",
        "F12" => "F12",
        "F13" => "F13",
        "F14" => "F14",
        "F15" => "F15",
        "F16" => "F16",
        "F17" => "F17",
        "F18" => "F18",
        "F19" => "F19",
        "F20" => "F20",
        "F21" => "F21",
        "F22" => "F22",
        "F23" => "F23",
        "F24" => "F24",
        "NUMPAD0" | "NUM0" => "KP_0",
        "NUMPAD1" | "NUM1" => "KP_1",
        "NUMPAD2" | "NUM2" => "KP_2",
        "NUMPAD3" | "NUM3" => "KP_3",
        "NUMPAD4" | "NUM4" => "KP_4",
        "NUMPAD5" | "NUM5" => "KP_5",
        "NUMPAD6" | "NUM6" => "KP_6",
        "NUMPAD7" | "NUM7" => "KP_7",
        "NUMPAD8" | "NUM8" => "KP_8",
        "NUMPAD9" | "NUM9" => "KP_9",
        _ => {
            if let Some(rest) = upper.strip_prefix("KEY") {
                return key_name_fallback(rest);
            }
            if let Some(rest) = upper.strip_prefix("DIGIT") {
                return key_name_fallback(rest);
            }
            return None;
        }
    };
    Some(single)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{ShortcutAction, ShortcutsSettings};

    #[test]
    fn every_default_accelerator_has_a_portal_trigger() {
        let defaults = ShortcutsSettings::default();
        for binding in &defaults.bindings {
            let trigger = to_xdg_trigger(&binding.accelerator)
                .unwrap_or_else(|error| panic!("{}: {error}", binding.accelerator));
            assert!(!trigger.is_empty(), "{}", binding.accelerator);
        }
        assert_eq!(
            to_xdg_trigger(ShortcutAction::VolumeUp.default_accelerator()).unwrap(),
            "Page_Up"
        );
        assert_eq!(
            to_xdg_trigger(ShortcutAction::Skip.default_accelerator()).unwrap(),
            "End"
        );
    }

    #[test]
    fn modifiers_are_canonical_and_deduplicated() {
        assert_eq!(
            to_xdg_trigger("Shift+CommandOrControl+Ctrl+KeyA").unwrap(),
            "CTRL+SHIFT+a"
        );
        assert_eq!(to_xdg_trigger("Ctrl+Alt+R").unwrap(), "CTRL+ALT+r");
        assert_eq!(to_xdg_trigger("Alt+D").unwrap(), "ALT+d");
    }

    #[test]
    fn physical_code_names_and_media_keys_are_supported() {
        assert_eq!(to_xdg_trigger("Digit1").unwrap(), "1");
        assert_eq!(to_xdg_trigger("KeyZ").unwrap(), "z");
        assert_eq!(
            to_xdg_trigger("AudioVolumeUp").unwrap(),
            "XF86AudioRaiseVolume"
        );
        assert_eq!(to_xdg_trigger("NumpadAdd").unwrap(), "KP_Add");
    }

    #[test]
    fn unknown_or_ambiguous_accelerators_are_rejected() {
        assert!(to_xdg_trigger("Ctrl+NotAKey").is_err());
        assert!(to_xdg_trigger("Ctrl+A+B").is_err());
        assert!(to_xdg_trigger("Ctrl+").is_err());
        assert!(to_xdg_trigger("Shift").is_err());
    }
}
