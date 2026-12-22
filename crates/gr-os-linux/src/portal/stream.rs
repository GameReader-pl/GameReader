//! Dedicated PipeWire consumer for one authorized ScreenCast stream.
//!
//! The portal hands us a PipeWire remote file descriptor and a node id. The
//! stream lives on its own thread with its own PipeWire main loop; the rest of
//! the app only ever sees the latest converted frame in a [`FrameStore`]. A
//! channel attached to that loop is the cooperative stop path, so dropping the
//! session does not wait for the compositor to close the stream first.

use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use pipewire as pw;
use pw::spa;
use pw::spa::param::video::VideoFormat;
use tracing::{debug, info, warn};

use super::super::frame::{FrameFormat, FrameStore, PixelFormat, MAX_DIMENSION};

/// How long the selection command waits for the first negotiated frame. A
/// portal that returns a stream but never delivers pixels is an error.
pub(crate) const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(8);

/// A compositor may deliver 60 fps while OCR reads at 4–10 Hz. Convert at most
/// this often; every other buffer is dequeued and returned unread, so the
/// capture thread cannot burn CPU converting frames nobody will read.
const MIN_CONVERT_INTERVAL: Duration = Duration::from_millis(80);

/// Owns the PipeWire loop thread and its stop channel.
pub(crate) struct PortalStream {
    stop: pw::channel::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl PortalStream {
    /// Starts consuming `node_id` from the portal's PipeWire `fd`.
    pub(crate) fn spawn(
        node_id: u32,
        fd: OwnedFd,
        frames: Arc<FrameStore>,
    ) -> Result<Self, String> {
        let (stop, stop_rx) = pw::channel::channel();
        let thread = thread::Builder::new()
            .name("portal-capture".to_owned())
            .spawn(move || run_loop(node_id, fd, frames, stop_rx))
            .map_err(|error| format!("failed to spawn the portal capture thread: {error}"))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }

    /// Stops the loop and joins the thread. Idempotent.
    pub(crate) fn stop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            if thread.join().is_err() {
                warn!("portal capture thread panicked");
            }
        }
    }
}

impl Drop for PortalStream {
    fn drop(&mut self) {
        self.stop();
    }
}

struct StreamUserData {
    format: spa::param::video::VideoInfoRaw,
    frames: Arc<FrameStore>,
    quit: pw::main_loop::MainLoopRc,
    reported_error: bool,
    last_converted: Option<Instant>,
}

impl StreamUserData {
    fn report(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        if !self.reported_error {
            warn!(%reason, "portal stream frame rejected");
            self.reported_error = true;
        }
        self.frames.close(reason);
        self.quit.quit();
    }
}

fn run_loop(
    node_id: u32,
    fd: OwnedFd,
    frames: Arc<FrameStore>,
    stop_rx: pw::channel::Receiver<()>,
) {
    let store = Arc::clone(&frames);
    if let Err(error) = run(node_id, fd, frames, stop_rx) {
        let message = format!("portal capture loop failed: {error}");
        store.close(message);
        warn!(%error, "portal capture loop failed");
    }
}

fn run(
    node_id: u32,
    fd: OwnedFd,
    frames: Arc<FrameStore>,
    stop_rx: pw::channel::Receiver<()>,
) -> Result<(), String> {
    let mainloop = pw::main_loop::MainLoopRc::new(None)
        .map_err(|error| format!("failed to create the PipeWire main loop: {error}"))?;
    let _stop = stop_rx.attach(mainloop.loop_(), {
        let mainloop = mainloop.clone();
        move |()| mainloop.quit()
    });

    let context = pw::context::ContextBox::new(mainloop.loop_(), None)
        .map_err(|error| format!("failed to create the PipeWire context: {error}"))?;
    let core = context
        .connect_fd(fd, None)
        .map_err(|error| format!("failed to connect to the portal PipeWire remote: {error}"))?;

    let stream = pw::stream::StreamBox::new(
        &core,
        "gamereader-portal-capture",
        pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )
    .map_err(|error| format!("failed to create the portal stream: {error}"))?;

    let user_data = StreamUserData {
        format: spa::param::video::VideoInfoRaw::new(),
        frames: Arc::clone(&frames),
        quit: mainloop.clone(),
        reported_error: false,
        last_converted: None,
    };

    let _listener = stream
        .add_local_listener_with_user_data(user_data)
        .state_changed(|_stream, user_data, _old, new| match new {
            pw::stream::StreamState::Error(reason) => user_data.report(reason),
            pw::stream::StreamState::Unconnected => {
                user_data.report("the portal stream disconnected");
            }
            _ => {}
        })
        .param_changed(|_stream, user_data, id, param| {
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            let Some(param) = param else {
                return;
            };
            let (media_type, media_subtype) =
                match spa::param::format_utils::parse_format(param) {
                    Ok(value) => value,
                    Err(error) => {
                        user_data.report(format!("could not parse the portal stream format: {error}"));
                        return;
                    }
                };
            if media_type != spa::param::format::MediaType::Video
                || media_subtype != spa::param::format::MediaSubtype::Raw
            {
                user_data.report("the portal stream is not raw video");
                return;
            }
            if let Err(error) = user_data.format.parse(param) {
                user_data.report(format!("could not parse the portal video format: {error}"));
                return;
            }
            let size = user_data.format.size();
            let pixel = pixel_format(user_data.format.format());
            // Only 8-bit formats are offered, so with HDR enabled on the
            // desktop the compositor has already mapped the stream to SDR;
            // the colorimetry (raw `spa_video_*` values) shows what it sent.
            debug!(
                width = size.width,
                height = size.height,
                format = ?user_data.format.format(),
                supported = pixel.is_some(),
                transfer_function = user_data.format.transfer_function(),
                color_primaries = user_data.format.color_primaries(),
                color_matrix = user_data.format.color_matrix(),
                color_range = user_data.format.color_range(),
                "portal stream format negotiated"
            );
            if pixel.is_none() {
                user_data.report(format!(
                    "unsupported portal pixel format {:?}; expected packed RGBA/RGBx/BGRx/BGRA/YUY2",
                    user_data.format.format()
                ));
            }
        })
        .process(|stream, user_data| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            if user_data
                .last_converted
                .is_some_and(|last| last.elapsed() < MIN_CONVERT_INTERVAL)
            {
                return;
            }
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            let chunk = data.chunk();
            if chunk.flags().contains(spa::buffer::ChunkFlags::CORRUPTED) {
                user_data.report("the portal stream delivered a corrupted frame");
                return;
            }
            let stride = chunk.stride();
            if stride <= 0 {
                user_data.report(format!("the portal stream reported stride {stride}"));
                return;
            }
            let offset = usize::try_from(chunk.offset()).unwrap_or(0);
            let size = usize::try_from(chunk.size()).unwrap_or(0);
            let Some(source) = data.data() else {
                user_data.report("the portal stream buffer has no mapped memory");
                return;
            };
            let Some(end) = offset.checked_add(size) else {
                user_data.report("the portal stream buffer offset overflowed");
                return;
            };
            if end > source.len() {
                user_data.report(format!(
                    "the portal stream buffer ends at {end} but only {} bytes are mapped",
                    source.len()
                ));
                return;
            }
            let negotiated = user_data.format.size();
            let Some(pixel) = pixel_format(user_data.format.format()) else {
                user_data.report(format!(
                    "unsupported portal pixel format {:?}",
                    user_data.format.format()
                ));
                return;
            };
            if negotiated.width == 0
                || negotiated.height == 0
                || negotiated.width > MAX_DIMENSION
                || negotiated.height > MAX_DIMENSION
            {
                user_data.report(format!(
                    "invalid portal frame size {}x{}",
                    negotiated.width, negotiated.height
                ));
                return;
            }
            let format = FrameFormat {
                width: negotiated.width,
                height: negotiated.height,
                stride: usize::try_from(stride).unwrap_or(0),
                format: pixel,
            };
            let mut rgba = user_data.frames.take_spare().unwrap_or_default();
            if let Err(error) =
                super::super::frame::to_rgba_into(&mut rgba, &source[offset..end], format)
            {
                user_data.report(error);
                return;
            }
            user_data.last_converted = Some(Instant::now());
            user_data.frames.publish_frame(format, rgba);
        })
        .register()
        .map_err(|error| format!("failed to register the portal stream listener: {error}"))?;

    let object = spa::pod::object!(
        spa::utils::SpaTypes::ObjectParamFormat,
        spa::param::ParamType::EnumFormat,
        spa::pod::property!(
            spa::param::format::FormatProperties::MediaType,
            Id,
            spa::param::format::MediaType::Video
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::MediaSubtype,
            Id,
            spa::param::format::MediaSubtype::Raw
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::RGBA,
            VideoFormat::RGBA,
            VideoFormat::RGBx,
            VideoFormat::BGRx,
            VideoFormat::BGRA,
            VideoFormat::RGB,
            VideoFormat::BGR,
            VideoFormat::YUY2
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            spa::utils::Rectangle {
                width: 1920,
                height: 1080
            },
            spa::utils::Rectangle {
                width: 1,
                height: 1
            },
            spa::utils::Rectangle {
                width: MAX_DIMENSION,
                height: MAX_DIMENSION
            }
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            spa::utils::Fraction { num: 30, denom: 1 },
            spa::utils::Fraction { num: 0, denom: 1 },
            spa::utils::Fraction {
                num: 1000,
                denom: 1
            }
        ),
    );
    let values: Vec<u8> = spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(object),
    )
    .map_err(|error| format!("failed to serialize the portal stream format: {error}"))?
    .0
    .into_inner();
    let pod = spa::pod::Pod::from_bytes(&values)
        .ok_or_else(|| "failed to read the serialized portal stream format".to_owned())?;
    let mut params = [pod];

    stream
        .connect(
            spa::utils::Direction::Input,
            Some(node_id),
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
            &mut params,
        )
        .map_err(|error| format!("failed to connect the portal stream: {error}"))?;

    info!(node_id, "portal stream connected");
    mainloop.run();
    info!(node_id, "portal stream loop stopped");
    Ok(())
}

fn pixel_format(format: VideoFormat) -> Option<PixelFormat> {
    match format {
        VideoFormat::RGBA => Some(PixelFormat::Rgba),
        VideoFormat::RGBx => Some(PixelFormat::Rgbx),
        VideoFormat::BGRx => Some(PixelFormat::Bgrx),
        VideoFormat::BGRA => Some(PixelFormat::Bgra),
        VideoFormat::RGB => Some(PixelFormat::Rgb),
        VideoFormat::BGR => Some(PixelFormat::Bgr),
        VideoFormat::YUY2 => Some(PixelFormat::Yuy2),
        _ => None,
    }
}
