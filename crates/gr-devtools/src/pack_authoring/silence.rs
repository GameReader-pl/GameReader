//! Speech pause reduction on mono 48 kHz PCM.

const FRAME: usize = 480; // 10 ms
const THRESHOLD: f32 = 0.007_943_282; // -42 dBFS RMS
const EDGE_PADDING: usize = 3; // 30 ms beside speech
const LONG_PAUSE: usize = 20; // Shorten pauses of at least 200 ms.
const KEPT_PAUSE: usize = 8; // Keep 80 ms inside an utterance.

pub(super) fn shorten_silence(pcm: &[f32]) -> Result<Vec<f32>, String> {
    let voiced: Vec<bool> = pcm
        .chunks(FRAME)
        .map(|frame| {
            frame.iter().map(|sample| sample * sample).sum::<f32>() / frame.len() as f32
                >= THRESHOLD * THRESHOLD
        })
        .collect();
    let Some(first) = voiced.iter().position(|v| *v) else {
        return Err("nagranie zawiera wyłącznie ciszę; oryginał pozostawiono bez zmian".into());
    };
    let last = voiced.iter().rposition(|v| *v).unwrap_or(first);
    let start = first.saturating_sub(EDGE_PADDING);
    let end = (last + 1 + EDGE_PADDING).min(voiced.len());
    let mut output = Vec::with_capacity(pcm.len());
    let mut cursor = start;
    while cursor < end {
        if voiced[cursor] {
            append_frames(&mut output, pcm, cursor, cursor + 1);
            cursor += 1;
            continue;
        }
        let pause_start = cursor;
        while cursor < end && !voiced[cursor] {
            cursor += 1;
        }
        if cursor - pause_start >= LONG_PAUSE && pause_start > start && cursor < end {
            append_frames(&mut output, pcm, pause_start, pause_start + KEPT_PAUSE / 2);
            let join = output.len();
            append_frames(&mut output, pcm, cursor - KEPT_PAUSE.div_ceil(2), cursor);
            // The cut is inside low-level audio, but its phase may differ.
            // Fade only 5 ms around the join; speech remains untouched.
            for offset in 0..240 {
                let gain = offset as f32 / 240.0;
                output[join - 1 - offset] *= gain;
                output[join + offset] *= gain;
            }
        } else {
            append_frames(&mut output, pcm, pause_start, cursor);
        }
    }
    Ok(output)
}

fn append_frames(out: &mut Vec<f32>, pcm: &[f32], start: usize, end: usize) {
    out.extend_from_slice(&pcm[start * FRAME..(end * FRAME).min(pcm.len())]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_speech_and_short_pauses() {
        let pcm = [
            vec![0.2; FRAME * 10],
            vec![0.; FRAME * 10],
            vec![0.1; FRAME * 5],
        ]
        .concat();
        assert_eq!(shorten_silence(&pcm).unwrap(), pcm);
    }

    #[test]
    fn trims_edges_and_shortens_long_internal_pauses() {
        let pcm = [
            vec![0.; FRAME * 100],
            vec![0.2; FRAME * 10],
            vec![0.; FRAME * 100],
            vec![0.1; FRAME * 10],
            vec![0.; FRAME * 100],
        ]
        .concat();
        let expected = [
            vec![0.; FRAME * 3],
            vec![0.2; FRAME * 10],
            vec![0.; FRAME * 8],
            vec![0.1; FRAME * 10],
            vec![0.; FRAME * 3],
        ]
        .concat();
        assert_eq!(shorten_silence(&pcm).unwrap(), expected);
    }

    #[test]
    fn rejects_silent_clips_and_keeps_partial_frames() {
        assert!(shorten_silence(&vec![0.; FRAME]).is_err());
        assert_eq!(shorten_silence(&[0.1; 17]).unwrap(), vec![0.1; 17]);
    }
}
