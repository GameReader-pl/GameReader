use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use rodio::{mixer::Mixer, DeviceSinkBuilder, MixerDeviceSink};

use crate::stretch_source::{CHANNEL_COUNT, SAMPLE_RATE};
use crate::{output_devices::resolve_device, routed_source::RoutedSource, OutputPreference};

/// Endpoint refresh/retry interval, including while playback is idle.
pub const OUTPUT_CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// How often a fallback to the default device retries the preferred one. Each
/// retry that succeeds costs a short playback gap, so it is far slower than
/// [`OUTPUT_CHECK_INTERVAL`].
const FALLBACK_RETRY_INTERVAL: Duration = Duration::from_secs(10);

/// The live endpoint plus what it was opened for.
struct Connection {
    /// Held to keep the stream alive.
    _sink: MixerDeviceSink,
    /// Device that actually opened (the default when `fallback`).
    device_id: String,
    /// Device the preference resolved to. Compared on every refresh, so a
    /// fallback is not mistaken for a changed selection and torn down.
    resolved_id: String,
    /// The resolved device could not be opened; the default is playing instead.
    fallback: bool,
    opened_at: Instant,
}

/// Reconnectable output with a persistent mono 48 kHz mixer. Source cursors,
/// players, tempo and queued clips survive endpoint replacement. A brief gap
/// and loss of samples already buffered by the old endpoint are unavoidable.
pub struct OutputRouter {
    preference: OutputPreference,
    mixer: Mixer,
    source: RoutedSource,
    connection: Option<Connection>,
    failed: Arc<AtomicBool>,
    last_check: Instant,
    last_error: Option<String>,
}

impl std::fmt::Debug for OutputRouter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutputRouter")
            .field("preference", &self.preference)
            .field(
                "device_id",
                &self.connection.as_ref().map(|c| c.device_id.as_str()),
            )
            .field("last_error", &self.last_error)
            .finish_non_exhaustive()
    }
}

impl OutputRouter {
    /// Opens the selected device, falling back to the default if unavailable.
    pub fn new(preference: OutputPreference) -> Result<Self, String> {
        let (mixer, source) = rodio::mixer::mixer(CHANNEL_COUNT, SAMPLE_RATE);
        let mut router = Self {
            preference,
            mixer,
            source: RoutedSource::new(source),
            connection: None,
            failed: Arc::new(AtomicBool::new(false)),
            last_check: Instant::now(),
            last_error: None,
        };
        router.reconnect()?;
        Ok(router)
    }

    /// Persistent mixer for players and streaming sources.
    pub fn mixer(&self) -> &Mixer {
        &self.mixer
    }

    /// Checks selection/default changes and retries failed endpoints at most
    /// once per second. Call from the owning worker, even while idle.
    pub fn refresh(&mut self) {
        if self.last_check.elapsed() < OUTPUT_CHECK_INTERVAL {
            return;
        }
        self.last_check = Instant::now();
        match self.reconnect() {
            Ok(()) => self.last_error = None,
            Err(error) => {
                if self.last_error.as_ref() != Some(&error) {
                    tracing::warn!(%error, "audio output unavailable; will retry");
                }
                self.last_error = Some(error);
            }
        }
    }

    fn reconnect(&mut self) -> Result<(), String> {
        let selected = self.preference.get();
        let failed = self.failed.load(Ordering::Acquire);
        // A healthy manual selection needs no device enumeration at all; the
        // stream's error callback flags it if the endpoint goes away.
        if let Some(current) = &self.connection {
            if !failed
                && !current.fallback
                && selected.as_deref() == Some(current.resolved_id.as_str())
            {
                return Ok(());
            }
        }
        let resolved = resolve_device(selected.as_deref());
        if let (Some(current), Ok((id, _))) = (&self.connection, &resolved) {
            let retry_due =
                current.fallback && current.opened_at.elapsed() >= FALLBACK_RETRY_INTERVAL;
            if current.resolved_id == *id && !failed && !retry_due {
                return Ok(());
            }
        }
        let (resolved_id, device) = match resolved {
            Ok(resolved) => resolved,
            Err(error) => {
                self.connection = None;
                return Err(error);
            }
        };
        let (sink, device_id, fallback) = match self.open(device) {
            Ok(sink) => (sink, resolved_id.clone(), false),
            Err(error) if selected.is_none() => return Err(error),
            Err(error) => {
                // Keep the working default while the preferred device stays
                // unopenable, instead of tearing it down for a doomed retry.
                if let Some(current) = self.connection.as_mut().filter(|current| {
                    current.fallback && current.resolved_id == resolved_id && !failed
                }) {
                    current.opened_at = Instant::now();
                    return Ok(());
                }
                tracing::warn!(%error, requested_device = %resolved_id,
                    "selected audio output could not be opened; using the default");
                let (fallback_id, fallback) = resolve_device(None)?;
                (self.open(fallback)?, fallback_id, true)
            }
        };
        // Drop before reattaching: two endpoints must never advance one cursor.
        self.connection = None;
        self.failed.store(false, Ordering::Release);
        let mut sink = sink;
        sink.log_on_drop(false);
        sink.mixer().add(self.source.clone());
        tracing::info!(%device_id, requested_device = ?selected, fallback,
            device_sample_rate = sink.config().sample_rate().get(),
            device_channels = sink.config().channel_count().get(),
            "audio output connected");
        self.connection = Some(Connection {
            _sink: sink,
            device_id,
            resolved_id,
            fallback,
            opened_at: Instant::now(),
        });
        Ok(())
    }

    fn open(&self, device: rodio::cpal::Device) -> Result<MixerDeviceSink, String> {
        let failed = self.failed.clone();
        DeviceSinkBuilder::from_device(device)
            .map_err(|e| e.to_string())?
            .with_error_callback(move |error| {
                failed.store(true, Ordering::Release);
                tracing::warn!(%error, "audio output stream failed");
            })
            .open_sink_or_fallback()
            .map_err(|e| e.to_string())
    }
}
