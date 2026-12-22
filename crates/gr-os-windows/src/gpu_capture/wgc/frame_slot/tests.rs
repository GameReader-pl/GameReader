use std::cell::Cell;

use super::FrameSlot;

struct Frame<'a>(&'a Cell<usize>);

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn replacement_during_read_closes_only_after_readback() {
    let first = Cell::new(0);
    let next = Cell::new(0);
    let slot = FrameSlot::new();
    slot.receive(|| Some(Frame(&first)));
    slot.read(|_, _| {
        slot.receive(|| Some(Frame(&next)));
        assert_eq!(first.get(), 0);
    })
    .unwrap();
    assert_eq!(first.get(), 1);
    assert_eq!(next.get(), 0);
    slot.read(|frame, _| assert!(std::ptr::eq(frame.0, &next)))
        .unwrap();
    slot.close();
    assert_eq!(next.get(), 1);
}

#[test]
fn static_frame_keeps_arrival_time_across_failed_and_successful_reads() {
    let closes = Cell::new(0);
    let slot = FrameSlot::new();
    slot.receive(|| Some(Frame(&closes)));
    let at = slot.read(|_, at| Err::<(), _>(at)).unwrap().unwrap_err();
    assert_eq!(slot.read(|_, at| at).unwrap(), at);
    assert_eq!(closes.get(), 0);
    drop(slot);
    assert_eq!(closes.get(), 1);
}

#[test]
fn closing_during_read_rejects_late_frames_and_prevents_reuse() {
    let closes = Cell::new(0);
    let slot = FrameSlot::new();
    slot.receive(|| Some(Frame(&closes)));
    slot.read(|_, _| {
        slot.close();
        assert_eq!(closes.get(), 0);
        slot.receive(|| Some(Frame(&closes)));
        assert_eq!(closes.get(), 1);
    })
    .unwrap();
    assert_eq!(closes.get(), 2);
    assert_eq!(
        slot.read(|_, _| ()).unwrap_err(),
        "capture target was closed"
    );
}

#[test]
fn shutdown_prevents_dispatched_callbacks_from_touching_the_pool() {
    let closes = Cell::new(0);
    let slot = FrameSlot::new();
    slot.receive(|| Some(Frame(&closes)));
    slot.shutdown();
    slot.receive(|| panic!("pool already shut down"));
    assert_eq!(closes.get(), 1);
}

#[test]
fn resize_releases_old_frame_before_recreate_and_excludes_callbacks() {
    let closes = Cell::new(0);
    let slot = FrameSlot::new();
    slot.receive(|| Some(Frame(&closes)));
    slot.reset(|| {
        assert_eq!(closes.get(), 1);
        slot.receive(|| panic!("must not fetch from the old pool during resize"));
    });
    slot.receive(|| Some(Frame(&closes)));
    slot.read(|_, _| ()).unwrap();
    slot.close();
    assert_eq!(closes.get(), 2);
}
