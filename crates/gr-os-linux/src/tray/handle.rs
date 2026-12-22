use std::sync::Arc;

use ksni::blocking::{Handle, TrayMethods};

use super::item::StatusItem;
use super::{TrayEntry, TrayEvent, TrayImage, TraySpec};

/// A live tray item. Updates are no-ops once its D-Bus service has stopped.
pub struct LinuxTray {
    handle: Handle<StatusItem>,
}

impl std::fmt::Debug for LinuxTray {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("LinuxTray").finish_non_exhaustive()
    }
}

impl LinuxTray {
    /// Publishes the item on the session bus and registers it with the tray host.
    ///
    /// `on_event` runs on the tray's thread; it must hand the work elsewhere and
    /// not call back into this tray. Registration succeeds even with no tray
    /// host yet, and the item appears when one starts.
    ///
    /// The item deliberately claims no well-known D-Bus name: the Flatpak
    /// sandbox refuses the `org.kde.StatusNotifierItem-*` name, and hosts
    /// accept the connection's unique name.
    ///
    /// # Errors
    ///
    /// Returns a description when the icon is malformed, the session bus is
    /// unreachable or the tray host rejects the item.
    pub fn spawn(
        spec: TraySpec,
        on_event: impl Fn(TrayEvent) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let item = StatusItem {
            tooltip: spec.title.clone(),
            id: spec.id,
            title: spec.title,
            icon: argb_icon(spec.icon)?,
            entries: spec.entries,
            on_event: Arc::new(on_event),
        };
        let handle = item
            .disable_dbus_name(true)
            .assume_sni_available(true)
            .spawn()
            .map_err(|error| format!("failed to publish the tray item: {error}"))?;
        Ok(Self { handle })
    }

    /// Enables or disables the menu row with `target` as its id.
    pub fn set_enabled(&self, target: &str, value: bool) {
        self.handle.update(|item| {
            for entry in &mut item.entries {
                if let TrayEntry::Action { id, enabled, .. } = entry {
                    if *id == target {
                        *enabled = value;
                    }
                }
            }
        });
    }

    /// Replaces the tooltip. Text after the first line break is its body.
    pub fn set_tooltip(&self, tooltip: String) {
        self.handle.update(|item| item.tooltip = tooltip);
    }
}

/// StatusNotifierItem pixmaps are ARGB32 in network byte order.
fn argb_icon(image: TrayImage) -> Result<ksni::Icon, String> {
    let expected = u64::from(image.width) * u64::from(image.height) * 4;
    if u64::try_from(image.rgba.len()) != Ok(expected) {
        return Err("tray icon size does not match its dimensions".to_owned());
    }
    let (Ok(width), Ok(height)) = (i32::try_from(image.width), i32::try_from(image.height)) else {
        return Err("tray icon is too large".to_owned());
    };
    let mut data = image.rgba;
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1);
    }
    Ok(ksni::Icon {
        width,
        height,
        data,
    })
}
