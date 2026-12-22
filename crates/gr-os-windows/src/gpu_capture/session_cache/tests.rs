use super::*;

const WINDOW: SessionKey = SessionKey::Window { hwnd: 123 };
const MONITOR: SessionKey = SessionKey::Monitor { id: None };

fn acquire(cache: &Arc<SessionCache>, key: SessionKey) -> Session {
    cache.acquire(key, Caps::synthetic(true, true, None))
}

#[test]
fn picker_and_explicit_eviction_leave_ocr_session_intact() {
    let cache = Arc::new(SessionCache::default());
    let ocr = cache.lease(WINDOW);
    let session = Arc::downgrade(&acquire(&cache, WINDOW));
    let picker = cache.lease(WINDOW);
    assert!(Arc::ptr_eq(
        &session.upgrade().unwrap(),
        &acquire(&cache, WINDOW)
    ));
    drop(picker);
    cache.evict(&WINDOW);
    assert!(session.upgrade().is_some());
    assert!(!cache.state.lock().reaping);
    drop(ocr);
    assert!(session.upgrade().is_none());
    assert!(cache.peek(&WINDOW).is_none());
}

#[test]
fn display_change_resets_backends_but_preserves_the_lease() {
    let cache = Arc::new(SessionCache::default());
    let task = cache.lease(MONITOR);
    let old = acquire(&cache, MONITOR);
    cache.clear();
    let new = acquire(&cache, MONITOR);
    assert!(!Arc::ptr_eq(&old, &new));
    assert!(!cache.state.lock().reaping);
    drop(task);
    assert!(cache.peek(&MONITOR).is_none());
    assert_eq!(Arc::strong_count(&new), 1);
}

#[test]
fn preview_ttls_respect_in_flight_reads_and_need_no_new_capture() {
    let cache = Arc::new(SessionCache::default());
    let window = acquire(&cache, WINDOW);
    drop(acquire(&cache, MONITOR));
    let mut state = cache.state.lock();
    assert!(state.reaping);
    let window_expiry = state.deadlines[&WINDOW];
    let monitor_expiry = state.deadlines[&MONITOR];
    assert!(monitor_expiry >= window_expiry + (MONITOR_TTL - WINDOW_TTL));
    assert!(state.expire(window_expiry).is_empty());
    drop(window);
    assert_eq!(state.expire(window_expiry).len(), 1);
    assert!(state.entries.contains_key(&MONITOR));
    assert_eq!(state.expire(monitor_expiry).len(), 1);
    assert!(state.entries.is_empty());
    assert!(state.deadlines.is_empty());
}

#[test]
fn live_session_adopts_preview_and_cancels_its_deadline() {
    let cache = Arc::new(SessionCache::default());
    let preview = acquire(&cache, WINDOW);
    let task = cache.lease(WINDOW);
    assert!(Arc::ptr_eq(&preview, &acquire(&cache, WINDOW)));
    drop(preview);
    assert!(cache.state.lock().deadlines.is_empty());
    drop(task);
    assert!(cache.peek(&WINDOW).is_none());
}

#[test]
#[ignore = "waits for the real 30 s and 60 s GPU preview deadlines"]
fn idle_worker_expires_previews_without_engine_calls() {
    let cache = Arc::new(SessionCache::default());
    let window = Arc::downgrade(&acquire(&cache, WINDOW));
    let monitor = Arc::downgrade(&acquire(&cache, MONITOR));
    let start = Instant::now();
    thread::sleep(WINDOW_TTL + Duration::from_secs(2));
    assert!(window.upgrade().is_none());
    assert!(monitor.upgrade().is_some());
    thread::sleep((MONITOR_TTL + Duration::from_secs(2)).saturating_sub(start.elapsed()));
    assert!(monitor.upgrade().is_none());
    assert!(!cache.state.lock().reaping);
}
