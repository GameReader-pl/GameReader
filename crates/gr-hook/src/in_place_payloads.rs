use std::io;
use std::path::{Path, PathBuf};

use crate::payload_publisher::PayloadPublisher;

/// Uses payloads where they already are. Right for a classic install, whose resource and
/// data directories are ordinary folders every process of the user can read.
#[derive(Debug, Clone, Copy, Default)]
pub struct InPlacePayloads;

impl PayloadPublisher for InPlacePayloads {
    fn publish(&self, source: &Path) -> io::Result<PathBuf> {
        Ok(source.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_the_source_path_unchanged() {
        let source = Path::new(r"C:\GameReader\hook\runtime\gr_hook_runtime_x64.dll");
        assert_eq!(InPlacePayloads.publish(source).unwrap(), source);
    }
}
