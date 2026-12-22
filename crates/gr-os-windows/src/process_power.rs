#![allow(unsafe_code)]
//! Session-log description of how Windows schedules the GameReader process.
//!
//! Windows can run a process in "efficiency mode" (EcoQoS): its threads go to
//! efficiency cores at low clocks. Task Manager's efficiency mode also drops
//! the priority class to idle. Under a game's load that starves capture and
//! OCR, so the session states both. `DEBUG` (developer mode only).
//!
//! Only an explicit setting can be read back. When the process leaves the
//! decision to Windows (`system_managed`), Windows may still throttle it
//! while it has no foreground window; the API does not report that.

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::System::Threading::{
    GetCurrentProcess, GetPriorityClass, GetProcessInformation, ProcessPowerThrottling,
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
    IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
    PROCESS_POWER_THROTTLING_STATE, REALTIME_PRIORITY_CLASS,
};

/// The process's explicit EcoQoS setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EcoQos {
    /// No explicit setting: Windows decides per its own heuristics.
    SystemManaged,
    /// Efficiency mode is on (for example set from Task Manager).
    On,
    /// The process opted out of throttling.
    Off,
}

fn eco_qos(control_mask: u32, state_mask: u32) -> EcoQos {
    let bit = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
    if control_mask & bit == 0 {
        EcoQos::SystemManaged
    } else if state_mask & bit != 0 {
        EcoQos::On
    } else {
        EcoQos::Off
    }
}

fn priority_class_name(class: u32) -> &'static str {
    match class {
        value if value == IDLE_PRIORITY_CLASS.0 => "idle",
        value if value == BELOW_NORMAL_PRIORITY_CLASS.0 => "below_normal",
        value if value == NORMAL_PRIORITY_CLASS.0 => "normal",
        value if value == ABOVE_NORMAL_PRIORITY_CLASS.0 => "above_normal",
        value if value == HIGH_PRIORITY_CLASS.0 => "high",
        value if value == REALTIME_PRIORITY_CLASS.0 => "realtime",
        _ => "unknown",
    }
}

/// Logs the process's EcoQoS setting and priority class.
pub(crate) fn log_process_power_state() {
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ..Default::default()
    };
    // SAFETY: the pseudo-handle needs no closing and `state` is valid writable
    // storage of exactly the size passed.
    let queried = unsafe {
        GetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw mut state).cast::<c_void>(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
    // SAFETY: the pseudo-handle is always valid for the current process.
    let priority = unsafe { GetPriorityClass(GetCurrentProcess()) };
    match queried {
        Ok(()) => tracing::debug!(
            eco_qos = ?eco_qos(state.ControlMask, state.StateMask),
            ignore_timer_resolution =
                state.StateMask & PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION != 0,
            priority_class = priority_class_name(priority),
            "process power state"
        ),
        Err(error) => tracing::debug!(
            %error,
            priority_class = priority_class_name(priority),
            "process power state (EcoQoS unreadable)"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eco_qos_reads_the_execution_speed_bit() {
        let bit = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
        assert_eq!(eco_qos(0, 0), EcoQos::SystemManaged);
        assert_eq!(eco_qos(0, bit), EcoQos::SystemManaged);
        assert_eq!(eco_qos(bit, bit), EcoQos::On);
        assert_eq!(eco_qos(bit, 0), EcoQos::Off);
    }

    #[test]
    fn priority_classes_have_readable_names() {
        assert_eq!(priority_class_name(IDLE_PRIORITY_CLASS.0), "idle");
        assert_eq!(priority_class_name(NORMAL_PRIORITY_CLASS.0), "normal");
        assert_eq!(priority_class_name(0), "unknown");
    }
}
