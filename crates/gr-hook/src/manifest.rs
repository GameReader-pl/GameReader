//! Plugin package manifest: `manifest.json` inside a plugin `.zip`, carrying the plugin's
//! self-description. The `.zip` also holds exactly one `.dll`; its architecture is sniffed
//! from the PE header (see [`crate::arch_of_dll`]), not declared here. The target process is
//! chosen per session, so no process name is recorded.

use std::io::Read;
use std::path::Path;

use serde::Deserialize;

/// Parsed `manifest.json` from a plugin package `.zip`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct PluginManifest {
    pub game_id: String,
    pub display_name: String,
}

/// Read `manifest.json` directly from a package zip without extracting anything else.
pub fn read_manifest(zip_path: &Path) -> Result<PluginManifest, String> {
    let file =
        std::fs::File::open(zip_path).map_err(|e| format!("open {}: {e}", zip_path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("read zip {}: {e}", zip_path.display()))?;
    let mut entry = archive
        .by_name("manifest.json")
        .map_err(|e| format!("manifest.json in {}: {e}", zip_path.display()))?;
    let mut json = String::new();
    entry
        .read_to_string(&mut json)
        .map_err(|e| format!("read manifest.json in {}: {e}", zip_path.display()))?;
    serde_json::from_str(&json)
        .map_err(|e| format!("parse manifest.json in {}: {e}", zip_path.display()))
}

#[cfg(test)]
mod tests {
    use super::PluginManifest;

    #[test]
    fn parses_manifest() {
        let json = r#"{
            "game_id": "red-dead-redemption-2",
            "display_name": "Red Dead Redemption 2"
        }"#;
        let manifest: PluginManifest = serde_json::from_str(json).expect("parse");
        assert_eq!(manifest.game_id, "red-dead-redemption-2");
        assert_eq!(manifest.display_name, "Red Dead Redemption 2");
    }
}
