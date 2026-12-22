use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};

/// ZIP scans issue absolute seeks to the start of each local header and
/// again to its data. Preserve read-ahead for nearby headers: BufReader's
/// ordinary absolute seek would discard the entire buffer for each clip.
pub(super) struct ArchiveReader {
    inner: BufReader<File>,
    position: u64,
}

impl ArchiveReader {
    pub(super) fn new(file: File) -> Self {
        Self {
            inner: BufReader::with_capacity(1024 * 1024, file),
            position: 0,
        }
    }
}

impl Read for ArchiveReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.position += n as u64;
        Ok(n)
    }
}

impl Seek for ArchiveReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if let SeekFrom::Start(target) = pos {
            if let Some(delta) = target.checked_sub(self.position) {
                if delta <= self.inner.buffer().len() as u64 {
                    self.inner.seek_relative(delta as i64)?;
                    self.position = target;
                    return Ok(target);
                }
            }
        }
        self.position = self.inner.seek(pos)?;
        Ok(self.position)
    }

    fn stream_position(&mut self) -> io::Result<u64> {
        Ok(self.position)
    }
}
