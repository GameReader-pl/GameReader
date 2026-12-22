//! V5 framing. The digest covers all lengths and compressed bytes. Independent
//! DEFLATE streams let large packs use the existing Rayon pool on cache hits.

use std::io::Write;

use flate2::{write::DeflateEncoder, Compression, Decompress, FlushDecompress, Status};
use rayon::prelude::*;

pub(super) const MAGIC: &[u8; 4] = b"GRI5";
const BLOCK: usize = 512 * 1024;
const HEADER: usize = MAGIC.len() + blake3::OUT_LEN + size_of::<u64>();

pub(super) fn encode(payload: &[u8]) -> std::io::Result<Vec<u8>> {
    let chunks: Vec<_> = payload
        .par_chunks(BLOCK)
        .map(|part| {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::new(4));
            encoder.write_all(part)?;
            encoder.finish()
        })
        .collect::<std::io::Result<_>>()?;

    let mut bytes = Vec::with_capacity(HEADER + chunks.iter().map(|c| c.len() + 4).sum::<usize>());
    bytes.extend_from_slice(MAGIC);
    let digest = bytes.len()..bytes.len() + blake3::OUT_LEN;
    bytes.resize(digest.end, 0);
    bytes.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    for chunk in chunks {
        bytes.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&chunk);
    }
    let hash = blake3::hash(&bytes[digest.end..]);
    bytes[digest].copy_from_slice(hash.as_bytes());
    Ok(bytes)
}

pub(super) fn decode(body: &[u8]) -> Option<Vec<u8>> {
    let (digest, body) = body.split_at_checked(blake3::OUT_LEN)?;
    if blake3::hash(body).as_bytes() != digest {
        return None;
    }
    let (size, mut rest) = body.split_first_chunk::<8>()?;
    let size = usize::try_from(u64::from_le_bytes(*size)).ok()?;
    let mut chunks = Vec::new();
    for i in 0..size.div_ceil(BLOCK) {
        let (len, tail) = rest.split_first_chunk::<4>()?;
        let (chunk, tail) = tail.split_at_checked(u32::from_le_bytes(*len) as usize)?;
        // DEFLATE needs at least two bits per 258-byte back-reference.
        // Reject impossible declarations before allocating the output.
        if chunk.len().saturating_mul(1032) < (size - i * BLOCK).min(BLOCK) {
            return None;
        }
        chunks.push(chunk);
        rest = tail;
    }
    if !rest.is_empty() {
        return None;
    }

    let mut payload = Vec::new();
    payload.try_reserve_exact(size).ok()?;
    payload.resize(size, 0);
    payload
        .par_chunks_mut(BLOCK)
        .zip(chunks)
        .try_for_each(|(out, compressed)| {
            let mut decoder = Decompress::new(false);
            let status = decoder
                .decompress(compressed, out, FlushDecompress::Finish)
                .ok()?;
            (status == Status::StreamEnd
                && decoder.total_out() == out.len() as u64
                && decoder.total_in() == compressed.len() as u64)
                .then_some(())
        })?;
    Some(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_blocks_round_trip_and_damage_is_rejected() {
        let payload = vec![b'x'; BLOCK * 2 + 19];
        let bytes = encode(&payload).unwrap();
        let mut body = bytes[MAGIC.len()..].to_vec();
        assert_eq!(decode(&body).unwrap(), payload);
        assert!(decode(&body[..body.len() - 1]).is_none());
        body[blake3::OUT_LEN + 10] ^= 1;
        assert!(decode(&body).is_none());
    }

    #[test]
    fn even_a_checksummed_frame_must_have_exact_lengths() {
        let bytes = encode(b"small payload").unwrap();
        let mut body = bytes[MAGIC.len()..].to_vec();
        for size in [1u64, 15, u64::MAX] {
            let (digest, rest) = body.split_at_mut(blake3::OUT_LEN);
            rest[..8].copy_from_slice(&size.to_le_bytes());
            digest.copy_from_slice(blake3::hash(rest).as_bytes());
            assert!(decode(&body).is_none());
        }
    }
}
