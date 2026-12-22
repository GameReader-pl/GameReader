//! Frame format negotiation and conversion shared by the portal stream and
//! the `ScreenCapture` adapter.
//!
//! The PipeWire stream is negotiated by the compositor. Its buffer stride is
//! not necessarily `width * bytes_per_pixel`, and the packed channel order is
//! not always RGBA. This module is the single place that turns a mapped buffer
//! into the tightly packed RGBA rows consumed by `gr-ocr`; it has no PipeWire
//! types, so the conversion rules are unit-testable without a session.

mod convert;
mod format;
mod region;
mod store;

pub(crate) use convert::to_rgba_into;
pub(crate) use format::{FrameFormat, PixelFormat, MAX_DIMENSION};
pub(crate) use region::frame_region;
pub(crate) use store::{Frame, FrameStore};
