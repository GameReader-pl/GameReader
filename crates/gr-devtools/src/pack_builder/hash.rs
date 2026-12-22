//! Stream-read a fully-written zip through blake3 to compute the checksum
//! and authoritative byte count. Independent of the zip writer so the hash
//! matches what a fetcher sees when downloading the file.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use blake3::Hasher;

use super::types::{io_err, PackBuildError};

/// Buffer size used by [`hash_output_zip`]. 1 MiB amortises the per-chunk
/// `blake3::Hasher::update` overhead while staying friendly on
/// memory-constrained machines.
const HASH_BUF: usize = 1 << 20;

pub(super) fn hash_output_zip(path: &Path) -> Result<(String, u64), PackBuildError> {
    let file = File::open(path).map_err(|e| io_err(path, e))?;
    let file_size = file.metadata().map_err(|e| io_err(path, e))?.len();
    let mut reader = BufReader::with_capacity(HASH_BUF, file);
    let mut hasher = Hasher::new();
    let mut buf = vec![0u8; HASH_BUF];
    loop {
        let read = reader.read(&mut buf).map_err(|e| io_err(path, e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok((hasher.finalize().to_hex().to_string(), file_size))
}
