use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use gr_hook_abi::HookError;
use gr_hook_plugins_core::game_engines::gms2::GameMakerFunctionIndex;
use gr_hook_plugins_core::text_renderers::scribble93;
use gr_hook_plugins_core::PluginHost;

pub(super) static CALLERS: OnceLock<CallerIndex> = OnceLock::new();

#[derive(Debug)]
pub(super) struct CallerIndex {
    functions: GameMakerFunctionIndex,
    selected: Mutex<HashMap<u32, bool>>,
}

impl CallerIndex {
    pub(super) fn load(host: &PluginHost, module_base: usize) -> Result<Self, HookError> {
        Ok(Self {
            functions: GameMakerFunctionIndex::load(host, module_base)?,
            selected: Mutex::new(HashMap::new()),
        })
    }

    pub(super) fn is_selected(&self, host: &PluginHost, return_rva: u32) -> bool {
        let Some(begin) = self.functions.function_start(return_rva) else {
            return false;
        };
        let mut selected = self.selected.lock().unwrap_or_else(|e| e.into_inner());
        *selected.entry(begin).or_insert_with(|| {
            self.functions
                .function_name(host, begin)
                .is_some_and(|name| is_selected_name(&name))
        })
    }

    pub(super) fn has_function(&self, return_rva: u32) -> bool {
        self.functions.function_start(return_rva).is_some()
    }

    pub(super) fn scribble_start(&self, host: &PluginHost) -> Option<u32> {
        self.functions
            .find_unique_function_named(host, scribble93::ENTRY_FUNCTION_NAME)
    }
}

fn is_selected_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("gml_object_o_")
        && (lower.contains("textbox") || lower.contains("intro") || lower.contains("cutscene"))
        && lower != "gml_object_o_textbox_create_0"
        && lower != "gml_object_o_textbox_draw_64"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_event_filter_is_preserved() {
        assert!(is_selected_name("gml_Object_o_TextBox_Alarm_0"));
        assert!(is_selected_name("gml_Object_o_mouse_cutscene_Step_0"));
        assert!(!is_selected_name("gml_Object_o_TextBox_Draw_64"));
        assert!(!is_selected_name("gml_Object_o_menu_control_Draw_0"));
    }
}
