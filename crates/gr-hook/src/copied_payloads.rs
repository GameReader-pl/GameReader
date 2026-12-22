use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::payload_publisher::PayloadPublisher;

/// Hex digits of the content hash naming a published build's folder. 64 bits is plenty to
/// tell apart the handful of builds of one payload that can coexist in the directory.
const HASH_HEX_LEN: usize = 16;

/// Suffix of a copy still being written; renamed into place once complete.
const PARTIAL_SUFFIX: &str = ".partial";

/// Copies payloads into a directory that processes outside the app can read, one folder per
/// content hash: `<dir>/<blake3[..16]>/<original file name>`.
///
/// Content addressing is what makes copying safe here. A runtime loaded into a game stays
/// mapped — and so locked — until the game exits, so a fixed path could never be refreshed
/// after an app update. With the hash in the folder an unchanged payload resolves to the
/// file already there, and a changed one lands beside the locked copy instead of on top of
/// it. The file name itself is kept: the injector recognises a runtime already in the game
/// by its module file name, so renaming it would hide a resident runtime and get a second
/// one injected.
#[derive(Debug, Clone)]
pub struct CopiedPayloads {
    dir: PathBuf,
}

impl CopiedPayloads {
    /// Publishes into `dir`, which is created on first use.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }
}

impl PayloadPublisher for CopiedPayloads {
    fn publish(&self, source: &Path) -> io::Result<PathBuf> {
        let file_name = source.file_name().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} has no file name", source.display()),
            )
        })?;
        let bytes = fs::read(source)?;
        let hash = blake3::hash(&bytes).to_hex()[..HASH_HEX_LEN].to_owned();
        let build_dir = self.dir.join(&hash);
        let dest = build_dir.join(file_name);
        if dest.is_file() {
            return Ok(dest);
        }

        fs::create_dir_all(&build_dir)?;
        // Write beside the destination and rename into place, so a crash mid-copy can never
        // leave a truncated file under a name that claims to hold the full content.
        let mut partial = dest.as_os_str().to_owned();
        partial.push(format!(".{}{PARTIAL_SUFFIX}", std::process::id()));
        let partial = PathBuf::from(partial);
        fs::write(&partial, &bytes)?;
        if let Err(error) = fs::rename(&partial, &dest) {
            let _ = fs::remove_file(&partial);
            if !dest.is_file() {
                return Err(error);
            }
        }
        tracing::info!(
            source = %source.display(),
            published = %dest.display(),
            "published hook payload outside the app package"
        );

        remove_superseded(&self.dir, &hash, Path::new(file_name));
        Ok(dest)
    }
}

/// Whether `name` is a folder this publisher created.
fn is_build_dir_name(name: &str) -> bool {
    name.len() == HASH_HEX_LEN && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Best-effort cleanup of `dir`: older builds of `file_name` (every build folder but
/// `current_hash` holding a file of that name) and copies a crashed or killed publish left
/// half-written. A build still mapped into a running game cannot be deleted, nor can a copy
/// another process is still writing; both stay until a later publish finds them unlocked.
fn remove_superseded(dir: &Path, current_hash: &str, file_name: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_build_dir_name(&name) || !entry.path().is_dir() {
            continue;
        }
        let build_dir = entry.path();
        remove_partials(&build_dir);
        if name == current_hash {
            continue;
        }
        let superseded = build_dir.join(file_name);
        if !superseded.is_file() {
            continue;
        }
        match fs::remove_file(&superseded) {
            Ok(()) => {
                tracing::debug!(file = %superseded.display(), "removed superseded hook payload");
                // Succeeds only once the folder is empty, which it is for a published build.
                let _ = fs::remove_dir(&build_dir);
            }
            Err(error) => tracing::debug!(
                file = %superseded.display(),
                %error,
                "kept superseded hook payload (likely still loaded in a game)"
            ),
        }
    }
}

fn remove_partials(build_dir: &Path) {
    let Ok(entries) = fs::read_dir(build_dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .ends_with(PARTIAL_SUFFIX)
            && fs::remove_file(entry.path()).is_ok()
        {
            tracing::debug!(file = %entry.path().display(), "removed an interrupted payload copy");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn copies_the_content_keeping_its_file_name() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let dll = source(src.path(), "gr_hook_runtime_x64.dll", b"runtime v1");

        let published = CopiedPayloads::new(out.path().join("hook"))
            .publish(&dll)
            .unwrap();

        assert_eq!(fs::read(&published).unwrap(), b"runtime v1");
        assert_eq!(
            published.file_name().unwrap(),
            "gr_hook_runtime_x64.dll",
            "the injector finds a resident runtime by its module file name"
        );
        let build = published.parent().unwrap().file_name().unwrap();
        assert!(is_build_dir_name(&build.to_string_lossy()));
    }

    #[test]
    fn unchanged_content_resolves_to_the_same_path() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let dll = source(src.path(), "gr_hook_runtime_x64.dll", b"runtime");
        let publisher = CopiedPayloads::new(out.path().to_path_buf());

        let first = publisher.publish(&dll).unwrap();
        let second = publisher.publish(&dll).unwrap();

        assert_eq!(first, second);
    }

    #[test]
    fn changed_content_gets_a_new_path_and_replaces_the_old_build() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let publisher = CopiedPayloads::new(out.path().to_path_buf());
        let dll = source(src.path(), "gr_hook_runtime_x64.dll", b"v1");
        let old = publisher.publish(&dll).unwrap();

        fs::write(&dll, b"v2").unwrap();
        let new = publisher.publish(&dll).unwrap();

        assert_ne!(old, new);
        assert_eq!(fs::read(&new).unwrap(), b"v2");
        assert!(!old.exists(), "an unlocked superseded build is removed");
        assert!(
            !old.parent().unwrap().exists(),
            "its emptied folder goes too"
        );
    }

    #[test]
    fn leaves_other_payloads_alone() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let publisher = CopiedPayloads::new(out.path().to_path_buf());
        let injector = publisher
            .publish(&source(src.path(), "gr_hook_injector_x64.exe", b"injector"))
            .unwrap();

        publisher
            .publish(&source(src.path(), "gr_hook_runtime_x64.dll", b"runtime"))
            .unwrap();

        assert!(
            injector.exists(),
            "a different payload is not a superseded build"
        );
    }

    #[test]
    fn interrupted_copies_are_cleaned_up() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let stale_dir = out.path().join("0123456789abcdef");
        fs::create_dir_all(&stale_dir).unwrap();
        let stale = stale_dir.join("gr_hook_runtime_x64.dll.4242.partial");
        fs::write(&stale, b"half").unwrap();

        CopiedPayloads::new(out.path().to_path_buf())
            .publish(&source(src.path(), "gr_hook_runtime_x64.dll", b"runtime"))
            .unwrap();

        assert!(!stale.exists());
    }

    #[test]
    fn missing_source_is_an_error() {
        let out = tempfile::tempdir().unwrap();
        let publisher = CopiedPayloads::new(out.path().to_path_buf());

        assert!(publisher.publish(&out.path().join("absent.dll")).is_err());
    }

    #[test]
    fn build_dirs_are_recognised_only_by_a_well_formed_hash() {
        assert!(is_build_dir_name("0123456789abcdef"));
        assert!(!is_build_dir_name("0123"));
        assert!(!is_build_dir_name("0123456789abcdeg"));
        assert!(!is_build_dir_name("logs"));
    }
}
