use super::DxgiRefreshError;

const MAX_DRAINED_FRAMES: usize = 16;

#[derive(Debug, Clone, Copy)]
pub(super) enum AcquireOutcome {
    Updated,
    NoChange,
    PointerOnly,
}

pub(super) fn drain(
    mut acquire: impl FnMut() -> Result<AcquireOutcome, DxgiRefreshError>,
) -> Result<(), DxgiRefreshError> {
    let mut saw_content = false;
    for _ in 0..MAX_DRAINED_FRAMES {
        match acquire()? {
            AcquireOutcome::Updated => saw_content = true,
            AcquireOutcome::NoChange => break,
            // A cached image may predate this drain. Keep looking for new
            // content until we have copied at least one update this time.
            AcquireOutcome::PointerOnly if saw_content => break,
            AcquireOutcome::PointerOnly => continue,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::AcquireOutcome::{NoChange, PointerOnly, Updated};
    use super::*;

    #[test]
    fn leading_pointer_updates_do_not_hide_content() {
        let mut frames = [
            PointerOnly,
            PointerOnly,
            Updated,
            Updated,
            PointerOnly,
            NoChange,
        ]
        .into_iter();
        drain(|| Ok(frames.next().unwrap())).unwrap();
        assert_eq!(frames.len(), 1);
    }

    #[test]
    fn no_change_stops_immediately() {
        let mut frames = [NoChange, Updated].into_iter();
        drain(|| Ok(frames.next().unwrap())).unwrap();
        assert_eq!(frames.len(), 1);
    }

    #[test]
    fn continuous_pointer_motion_is_bounded() {
        let mut calls = 0;
        drain(|| {
            calls += 1;
            Ok(PointerOnly)
        })
        .unwrap();
        assert_eq!(calls, MAX_DRAINED_FRAMES);
    }

    #[test]
    fn access_loss_reaches_the_recreation_path() {
        let result = drain(|| Err(DxgiRefreshError::AccessLost));
        assert!(matches!(result, Err(DxgiRefreshError::AccessLost)));
    }
}
