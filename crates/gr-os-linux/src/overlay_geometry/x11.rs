//! RandR monitor enumeration for the overlay coordinate mapping.

use x11rb::connection::Connection;
use x11rb::protocol::randr;

use super::mapping::X11Monitor;

/// Current monitor layout in the X11 root coordinate space.
#[cfg(target_os = "linux")]
pub(crate) fn monitors() -> Result<Vec<X11Monitor>, String> {
    let (connection, screen) = x11rb::connect(None)
        .map_err(|error| format!("could not connect to the X11 display: {error}"))?;
    let root = connection.setup().roots[screen].root;
    let reply = randr::get_monitors(&connection, root, true)
        .map_err(|error| format!("could not query RandR monitors: {error}"))?
        .reply()
        .map_err(|error| format!("could not read RandR monitor geometry: {error}"))?;
    let monitors = reply
        .monitors
        .into_iter()
        .filter(|monitor| monitor.width > 0 && monitor.height > 0)
        .map(|monitor| X11Monitor {
            x: i32::from(monitor.x),
            y: i32::from(monitor.y),
            width: u32::from(monitor.width),
            height: u32::from(monitor.height),
        })
        .collect::<Vec<_>>();
    Ok(monitors)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn monitors() -> Result<Vec<X11Monitor>, String> {
    Err("X11 monitor geometry is only available on Linux".to_owned())
}
