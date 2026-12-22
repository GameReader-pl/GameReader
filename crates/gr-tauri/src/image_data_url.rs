//! Reading image files off disk as `data:` URLs for the frontend.
//!
//! The webview cannot read arbitrary files: Tauri's asset protocol
//! (`convertFileSrc`) only serves paths matching the configured
//! `assetProtocol.scope`, and that scope cannot cover a library the user may
//! have moved to any drive, nor a wizard-picked source image from anywhere on
//! disk. Widening the scope to `**` would hand the webview read access to the
//! whole filesystem, so instead the two commands that need such previews
//! (`voice_packs::read_library_image`, `pack_authoring::read_image_file`) read
//! the bytes here — a `#[tauri::command]` has full filesystem access with no
//! scope involved — and hand back a `data:` URL.

use std::path::{Component, Path};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};

/// Reads `path` and encodes it as a `data:<mime>;base64,…` URL.
///
/// A missing file is `Ok(None)`, not an error: "this pack has no cover" is an
/// expected, non-exceptional case and the caller renders a placeholder.
pub async fn read_as_data_url(path: &Path) -> Result<Option<String>, String> {
    let bytes = match tokio::fs::read(path).await {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mime = mime_from_extension(path);
    Ok(Some(format!("data:{mime};base64,{}", BASE64.encode(bytes))))
}

/// Best-effort MIME from the file extension. Only the formats the pack format
/// and the wizard's file picker accept are recognized.
pub fn mime_from_extension(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("jpg" | "jpeg") => "image/jpeg",
        _ => "application/octet-stream",
    }
}

/// Rejects anything that would let a caller-supplied relative path escape the
/// root it is about to be joined onto.
///
/// `..` is the obvious case, but `Path::join` also **discards the root
/// entirely** when the joined path is absolute (`root.join("C:/secrets")` is
/// `C:/secrets`), so an absolute path or a bare drive prefix has to be rejected
/// here too — checking only for `..` would leave the guard trivially bypassable.
pub fn ensure_contained(rel_path: &str) -> Result<(), String> {
    let rel = Path::new(rel_path);
    let escapes = rel.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::Prefix(_) | Component::RootDir
        )
    });
    if escapes {
        return Err(format!(
            "path must be relative and stay inside the library root, got `{rel_path}`"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_are_contained() {
        assert!(ensure_contained("library/local/voice-packs/x/images/cover.jpg").is_ok());
        assert!(ensure_contained("images\\cover.png").is_ok());
    }

    #[test]
    fn parent_components_are_rejected() {
        assert!(ensure_contained("library/../../secrets.txt").is_err());
        #[cfg(windows)]
        assert!(ensure_contained("..\\secrets.txt").is_err());
    }

    #[test]
    fn absolute_paths_are_rejected() {
        // The bug this guards: `root.join(absolute)` silently drops `root`.
        assert!(ensure_contained("/etc/passwd").is_err());
        #[cfg(windows)]
        {
            assert!(ensure_contained("C:/Windows/System32/config/SAM").is_err());
            assert!(ensure_contained("\\\\server\\share\\file").is_err());
        }
    }

    #[test]
    fn mime_is_derived_from_the_extension() {
        assert_eq!(mime_from_extension(Path::new("a/cover.JPG")), "image/jpeg");
        assert_eq!(mime_from_extension(Path::new("a/cover.png")), "image/png");
        assert_eq!(mime_from_extension(Path::new("a/cover.webp")), "image/webp");
        assert_eq!(
            mime_from_extension(Path::new("a/cover.bin")),
            "application/octet-stream"
        );
    }
}
