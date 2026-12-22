use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::plugin::HOST;
#[cfg(all(windows, target_arch = "x86_64"))]
use crate::sites::CALLERS;
use gr_hook_plugins_core::text_renderers::scribble93;

const REAPPEAR_AFTER: Duration = Duration::from_millis(500);
type SeenByCaller = HashMap<u32, HashMap<String, Instant>>;

static LAST_SEEN: OnceLock<Mutex<SeenByCaller>> = OnceLock::new();

fn should_emit(caller: u32, raw: &str, now: Instant, seen: &mut SeenByCaller) -> bool {
    let lines = seen.entry(caller).or_default();
    if let Some(previous) = lines.get_mut(raw) {
        let emit = now.duration_since(*previous) >= REAPPEAR_AFTER;
        *previous = now;
        emit
    } else {
        lines.insert(raw.to_owned(), now);
        true
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn capture_args(count: i32, raw_args: usize, rva: u32) {
    let Some(host) = HOST.get() else {
        return;
    };
    if !CALLERS
        .get()
        .is_some_and(|callers| callers.is_selected(host, rva))
    {
        return;
    }

    let Some(scribble93::ScribbleText { raw, text }) = scribble93::read_text(host, count, raw_args)
    else {
        return;
    };

    let seen = LAST_SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    let emit = should_emit(
        rva,
        &raw,
        Instant::now(),
        &mut seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner()),
    );
    if emit {
        host.emit_subtitle(&text, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_caller_and_line_can_reappear_after_a_gap() {
        let mut seen = HashMap::new();
        let start = Instant::now();
        assert!(should_emit(1, "line", start, &mut seen));
        assert!(!should_emit(
            1,
            "line",
            start + Duration::from_millis(400),
            &mut seen
        ));
        assert!(!should_emit(
            1,
            "line",
            start + Duration::from_millis(800),
            &mut seen
        ));
        assert!(should_emit(
            1,
            "line",
            start + Duration::from_millis(1300),
            &mut seen
        ));
        assert!(should_emit(
            2,
            "line",
            start + Duration::from_millis(1300),
            &mut seen
        ));
    }
}
