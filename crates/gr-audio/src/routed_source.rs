use std::sync::{Arc, Mutex};
use std::time::Duration;

use rodio::{mixer::MixerSource, Source};

use crate::stretch_source::{CHANNEL_COUNT, SAMPLE_RATE};

/// Keeps the mixer cursor alive when an endpoint stream is destroyed. Only one
/// endpoint owns a clone at a time; the mutex synchronizes stream teardown.
#[derive(Clone)]
pub(crate) struct RoutedSource(Arc<Mutex<MixerSource>>);

impl RoutedSource {
    pub(crate) fn new(source: MixerSource) -> Self {
        Self(Arc::new(Mutex::new(source)))
    }
}

impl Iterator for RoutedSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).next()
    }
}

impl Source for RoutedSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        CHANNEL_COUNT
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        SAMPLE_RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_preserves_cursor_and_queued_sources() {
        let (mixer, source) = rodio::mixer::mixer(CHANNEL_COUNT, SAMPLE_RATE);
        mixer.add(rodio::buffer::SamplesBuffer::new(
            CHANNEL_COUNT,
            SAMPLE_RATE,
            vec![0.1, 0.2, 0.3],
        ));
        let source = RoutedSource::new(source);
        let mut old_endpoint = source.clone();
        assert_eq!(old_endpoint.next(), Some(0.1));
        drop(old_endpoint);
        let mut new_endpoint = source.clone();
        assert_eq!(new_endpoint.next(), Some(0.2));
        assert_eq!(new_endpoint.next(), Some(0.3));
    }
}
