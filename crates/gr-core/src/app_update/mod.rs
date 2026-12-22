//! App self-update contracts: the status the frontend renders and the ports
//! `gr-update` drives. Adapters live in `gr-os-windows` (Microsoft Store) and
//! `gr-tauri` (standalone installer).

mod error;
mod ports;
mod status;

pub use error::{UpdateError, UpdateErrorKind};
pub use ports::{
    DownloadProgress, InstallGate, InstallPermit, PromptWindow, UpdateProgress, UpdateSource,
    UpdateStatusSink,
};
pub use status::{AppUpdatePhase, AppUpdateStatus, UpdateChannel, UpdateInfo};
