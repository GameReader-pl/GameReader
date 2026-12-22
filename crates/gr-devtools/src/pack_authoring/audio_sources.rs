use super::natural_order::natural_cmp;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub(super) fn collect_sources(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut seen = HashSet::new();
    let mut sources = Vec::new();
    for path in paths {
        let canonical = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let is_dir = canonical.is_dir();
        visit(canonical, is_dir, &mut seen, &mut sources)?;
    }
    sources.sort_by(|a, b| {
        natural_cmp(
            &a.file_name().unwrap_or_default().to_string_lossy(),
            &b.file_name().unwrap_or_default().to_string_lossy(),
        )
        .then_with(|| a.cmp(b))
    });
    Ok(sources)
}

fn visit(
    canonical: PathBuf,
    is_dir: bool,
    seen: &mut HashSet<PathBuf>,
    sources: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if !seen.insert(canonical.clone()) {
        return Ok(());
    }
    if is_dir {
        for entry in std::fs::read_dir(&canonical).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() || kind.is_file() {
                visit(entry.path(), kind.is_dir(), seen, sources)?;
            }
        }
    } else if canonical
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            ["opus", "wav", "mp3", "flac", "ogg", "m4a"]
                .iter()
                .any(|ext| e.eq_ignore_ascii_case(ext))
        })
    {
        sources.push(canonical);
    }
    Ok(())
}

pub(super) fn is_opus(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("opus"))
}
