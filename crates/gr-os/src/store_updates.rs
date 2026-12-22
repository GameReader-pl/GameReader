use std::sync::Arc;

use gr_core::{PromptWindow, UpdateSource};

/// Update source of a Microsoft Store install. `None` on targets without a
/// Store. Only meaningful when [`crate::packaged_storage_root`] found a package.
#[must_use]
pub fn store_update_source(window: Arc<dyn PromptWindow>) -> Option<Arc<dyn UpdateSource>> {
    #[cfg(windows)]
    {
        Some(Arc::new(gr_os_windows::StoreUpdateSource::new(window)))
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}
