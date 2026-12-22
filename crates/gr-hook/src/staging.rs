//! Stage a plugin `.zip` (a `manifest.json` + one `.dll`) onto disk: read the manifest,
//! extract the DLL into a stable folder, and sniff its architecture from the PE header.
//! Shared by the repository-install and manual-import command paths (composition root).

use std::io::Read;
use std::path::{Path, PathBuf};

use gr_hook_ipc::HookArch;

use crate::manifest::{self, PluginManifest};

/// A plugin staged onto disk, ready to record in the DB and load in a session.
#[derive(Debug, Clone)]
pub struct StagedPlugin {
    pub game_id: String,
    pub display_name: String,
    /// The extracted `.dll` on disk.
    pub dll_path: PathBuf,
    /// Sniffed from the DLL's PE header.
    pub arch: HookArch,
}

/// Sniff a DLL's target architecture from its PE header (COFF `Machine` field).
pub fn arch_of_dll(path: &Path) -> Result<HookArch, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    arch_from_pe(&bytes).ok_or_else(|| format!("{} is not a recognized PE DLL", path.display()))
}

/// Parse the COFF `Machine` field: `MZ` (DOS) → `e_lfanew` → `PE\0\0` → Machine u16.
fn arch_from_pe(bytes: &[u8]) -> Option<HookArch> {
    if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
        return None;
    }
    let pe_off = u32::from_le_bytes(bytes[0x3C..0x40].try_into().ok()?) as usize;
    if bytes.len() < pe_off + 6 || &bytes[pe_off..pe_off + 4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes(bytes[pe_off + 4..pe_off + 6].try_into().ok()?);
    match machine {
        0x8664 => Some(HookArch::X64),
        0x014c => Some(HookArch::X86),
        _ => None,
    }
}

/// Stage the plugin `.zip` at `zip_path` into `dest_dir`: read `manifest.json`, extract the
/// package's single `.dll` (abi_stable cdylibs are self-contained), and sniff its arch.
/// `dest_dir` is created if missing.
pub fn stage_plugin(zip_path: &Path, dest_dir: &Path) -> Result<StagedPlugin, String> {
    let PluginManifest {
        game_id,
        display_name,
    } = manifest::read_manifest(zip_path)?;

    let file =
        std::fs::File::open(zip_path).map_err(|e| format!("open {}: {e}", zip_path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("read zip {}: {e}", zip_path.display()))?;

    let dll_name = single_dll_name(&mut archive, zip_path)?;
    let mut entry = archive
        .by_name(&dll_name)
        .map_err(|e| format!("entry `{dll_name}` in {}: {e}", zip_path.display()))?;
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read `{dll_name}`: {e}"))?;
    drop(entry);

    std::fs::create_dir_all(dest_dir).map_err(|e| format!("create {}: {e}", dest_dir.display()))?;
    // Flatten any directory in the entry name to just the file name.
    let file_name = Path::new(&dll_name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(dll_name.as_str());
    let dll_path = dest_dir.join(file_name);
    std::fs::write(&dll_path, &bytes).map_err(|e| format!("write {}: {e}", dll_path.display()))?;

    let arch = arch_of_dll(&dll_path)?;
    Ok(StagedPlugin {
        game_id,
        display_name,
        dll_path,
        arch,
    })
}

/// Name of the package's single `.dll` entry; errors if there are none or several.
fn single_dll_name(
    archive: &mut zip::ZipArchive<std::fs::File>,
    zip_path: &Path,
) -> Result<String, String> {
    let mut found: Option<String> = None;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("zip entry {i} in {}: {e}", zip_path.display()))?;
        let name = entry
            .name()
            .map_err(|e| format!("zip entry {i} in {}: {e}", zip_path.display()))?;
        if name.to_ascii_lowercase().ends_with(".dll") {
            if found.is_some() {
                return Err(format!(
                    "{} contains multiple .dll entries",
                    zip_path.display()
                ));
            }
            found = Some(name.into_owned());
        }
    }
    found.ok_or_else(|| format!("{} contains no .dll entry", zip_path.display()))
}

#[cfg(test)]
mod tests {
    use super::{arch_from_pe, stage_plugin};
    use gr_hook_ipc::HookArch;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    /// Minimal PE: `MZ` + e_lfanew(0x40) + `PE\0\0` + Machine.
    fn fake_pe(machine: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x46];
        bytes[0] = b'M';
        bytes[1] = b'Z';
        bytes[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
        bytes[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
        bytes
    }

    #[test]
    fn sniffs_pe_arch() {
        assert_eq!(arch_from_pe(&fake_pe(0x8664)), Some(HookArch::X64));
        assert_eq!(arch_from_pe(&fake_pe(0x014c)), Some(HookArch::X86));
        assert_eq!(arch_from_pe(&fake_pe(0x01c0)), None);
        assert_eq!(arch_from_pe(b"not a pe"), None);
    }

    #[test]
    fn stages_manifest_and_dll() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip_path = dir.path().join("rdr2_x64.zip");
        {
            let file = std::fs::File::create(&zip_path).expect("create zip");
            let mut zip = ZipWriter::new(file);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            zip.start_file("manifest.json", opts).expect("manifest");
            zip.write_all(br#"{"game_id":"rdr2","display_name":"RDR2"}"#)
                .expect("write manifest");
            zip.start_file("rdr2_plugin_x64.dll", opts).expect("dll");
            zip.write_all(&fake_pe(0x8664)).expect("write dll");
            zip.finish().expect("finish");
        }

        let out = dir.path().join("out");
        let staged = stage_plugin(&zip_path, &out).expect("stage");
        assert_eq!(staged.game_id, "rdr2");
        assert_eq!(staged.arch, HookArch::X64);
        assert_eq!(staged.dll_path, out.join("rdr2_plugin_x64.dll"));
        assert!(staged.dll_path.is_file());
    }
}
