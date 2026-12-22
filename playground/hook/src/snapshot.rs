use std::path::{Path, PathBuf};

use gr_hook::{arch_of_dll, HookArch};
use uuid::Uuid;

use crate::Result;

pub(crate) struct Snapshot {
    pub(crate) dll: PathBuf,
    pub(crate) arch: HookArch,
}

impl Snapshot {
    pub(crate) fn create(source: &Path) -> Result<Self> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/snapshots");
        Self::copy_into(source, &root)
    }

    fn copy_into(source: &Path, root: &Path) -> Result<Self> {
        let source = source
            .canonicalize()
            .map_err(|e| format!("Cannot open plugin {}: {e}", source.display()))?;
        // Validate before copying, using the production PE architecture reader.
        let arch = arch_of_dll(&source)?;
        let directory = root.join(Uuid::new_v4().to_string());
        std::fs::create_dir_all(&directory)?;
        let dll = directory.join("plugin.dll");
        std::fs::copy(&source, &dll)?;
        Ok(Self {
            dll: dll.canonicalize()?,
            arch,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Snapshot;

    #[test]
    fn snapshots_are_independent_and_leave_the_source_writable() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("built.dll");
        let mut pe = vec![0; 256];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        std::fs::write(&source, &pe).unwrap();
        let first = Snapshot::copy_into(&source, temp.path()).unwrap();
        pe[0xff] = 1;
        std::fs::write(&source, &pe).unwrap();
        let second = Snapshot::copy_into(&source, temp.path()).unwrap();
        assert_ne!(first.dll, second.dll);
        assert_eq!(std::fs::read(first.dll).unwrap()[0xff], 0);
        assert_eq!(std::fs::read(second.dll).unwrap()[0xff], 1);
        assert_eq!(second.arch, gr_hook::HookArch::X64);
    }
}
