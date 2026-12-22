/// Everything needed to show a tray item.
#[derive(Debug)]
pub struct TraySpec {
    /// Stable application identifier reported to the tray host.
    pub id: String,
    /// Name of the item, also the first line of its tooltip.
    pub title: String,
    /// Icon pixels.
    pub icon: TrayImage,
    /// Context menu, top to bottom.
    pub entries: Vec<TrayEntry>,
}

/// An uncompressed RGBA icon.
#[derive(Debug)]
pub struct TrayImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, row by row.
    pub rgba: Vec<u8>,
}

/// One row of the context menu.
#[derive(Debug, Clone)]
pub enum TrayEntry {
    /// A clickable row.
    Action {
        /// Reported back in [`TrayEvent::Action`].
        id: &'static str,
        /// Text shown to the user.
        label: &'static str,
        /// Whether the row can be clicked.
        enabled: bool,
    },
    /// A horizontal divider.
    Separator,
}

/// What the user did with the tray item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    /// The icon itself was activated (a left click on most hosts).
    Activated,
    /// A menu row was chosen.
    Action(&'static str),
}
