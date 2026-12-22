use super::*;

// Exercise the real DIB cache without reading any screen pixels.
fn touch(grabber: &mut GdiGrabber, dc: HDC, width: u32) -> usize {
    let mut bitmap = None;
    let result = grabber.capture_into(dc, width, 1, |surface| {
        bitmap = Some(surface.bitmap);
        Err("skip readback".to_owned())
    });
    assert_eq!(result.unwrap_err(), "skip readback");
    bitmap.unwrap()
}

#[test]
fn hit_reuses_bitmap_and_refreshes_eviction_order() {
    let screen = ScreenDc::acquire().unwrap();
    let mut grabber = GdiGrabber::new();
    let first = touch(&mut grabber, screen.handle(), 1);
    for width in 2..=DIB_CACHE_CAPACITY as u32 {
        touch(&mut grabber, screen.handle(), width);
    }
    assert_eq!(touch(&mut grabber, screen.handle(), 1), first);
    touch(&mut grabber, screen.handle(), DIB_CACHE_CAPACITY as u32 + 1);
    assert_eq!(grabber.surfaces.len(), DIB_CACHE_CAPACITY);
    assert_eq!(grabber.surfaces[&(1, 1)].bitmap, first);
    assert!(!grabber.surfaces.contains_key(&(2, 1)));
}
