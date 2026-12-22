use rodio::cpal::traits::{DeviceTrait, HostTrait};

/// Enumerates available output devices as stable IDs and display names.
/// Devices without a readable ID/name are omitted, never selected by index.
pub fn output_devices() -> Result<Vec<(String, String)>, String> {
    let host = rodio::cpal::default_host();
    let devices = host.output_devices().map_err(|e| e.to_string())?;
    Ok(devices
        .filter_map(|device| {
            Some((
                device.id().ok()?.to_string(),
                display_name(&device.description().ok()?),
            ))
        })
        .collect())
}

fn display_name(description: &rodio::cpal::DeviceDescription) -> String {
    // WASAPI stores the full Windows friendly name in extended, not name().
    #[cfg(target_os = "windows")]
    {
        if let Some(name) = description.extended().first() {
            return name.clone();
        }
        if let Some(driver) = description.driver() {
            if driver != description.name() {
                return format!("{} ({driver})", description.name());
            }
        }
    }
    description.name().to_owned()
}

pub(crate) fn resolve_device(
    selected: Option<&str>,
) -> Result<(String, rodio::cpal::Device), String> {
    let host = rodio::cpal::default_host();
    // Enumerate only for a manual selection, and lazily: `select_device` stops
    // at the first matching ID instead of reading every device's ID.
    let devices = match selected {
        Some(_) => Some(host.output_devices().map_err(|e| e.to_string())?),
        None => None,
    };
    select_device(
        selected,
        devices
            .into_iter()
            .flatten()
            .filter_map(|device| Some((device.id().ok()?.to_string(), device))),
        || {
            let device = host
                .default_output_device()
                .ok_or("no default audio output device")?;
            let id = device.id().map_err(|e| e.to_string())?.to_string();
            Ok((id, device))
        },
    )
}

fn select_device<T>(
    selected: Option<&str>,
    devices: impl IntoIterator<Item = (String, T)>,
    default: impl FnOnce() -> Result<(String, T), String>,
) -> Result<(String, T), String> {
    if let Some(id) = selected {
        if let Some(device) = devices.into_iter().find(|(actual, _)| actual == id) {
            return Ok(device);
        }
    }
    default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn full_windows_name_is_preserved_with_hardware_descriptor() {
        use rodio::cpal::DeviceDescriptionBuilder;

        let description = DeviceDescriptionBuilder::new("Speakers")
            .driver("Actual audio interface")
            .add_extended_line("Speakers (Actual audio interface)")
            .build();
        assert_eq!(
            display_name(&description),
            "Speakers (Actual audio interface)"
        );
        let fallback = DeviceDescriptionBuilder::new("Speakers")
            .driver("Actual audio interface")
            .build();
        assert_eq!(display_name(&fallback), "Speakers (Actual audio interface)");
        assert_eq!(
            display_name(&DeviceDescriptionBuilder::new("Virtual Speakers").build()),
            "Virtual Speakers"
        );
    }

    #[test]
    fn default_is_resolved_again_after_system_switch() {
        for current in ["speakers", "headphones"] {
            assert_eq!(
                select_device(None, Vec::<(String, ())>::new(), || Ok((
                    current.into(),
                    ()
                )))
                .unwrap()
                .0,
                current
            );
        }
    }

    #[test]
    fn manual_selection_is_stable_across_reordering_and_default_changes() {
        let devices = vec![("headphones".into(), 2), ("speakers".into(), 1)];
        assert_eq!(
            select_device(Some("speakers"), devices, || panic!(
                "default must not be read"
            ))
            .unwrap(),
            ("speakers".into(), 1)
        );
    }

    #[test]
    fn disconnected_selection_falls_back_then_recovers_on_reappearance() {
        let preference = Some("headphones");
        assert_eq!(
            select_device(preference, vec![("speakers".into(), 1)], || Ok((
                "speakers".into(),
                1
            )))
            .unwrap()
            .0,
            "speakers"
        );
        assert_eq!(
            select_device(preference, vec![("headphones".into(), 2)], || Ok((
                "speakers".into(),
                1
            )))
            .unwrap()
            .0,
            "headphones"
        );
    }

    #[test]
    fn no_available_endpoint_returns_error() {
        assert!(
            select_device(Some("missing"), Vec::<(String, ())>::new(), || Err(
                "no device".into()
            ))
            .is_err()
        );
    }
}
