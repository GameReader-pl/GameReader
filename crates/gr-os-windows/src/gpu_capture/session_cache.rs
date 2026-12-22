//! OCR tasks and picker reads hold explicit leases. Unscoped preview calls
//! reuse the same sessions until their idle deadline, even on a quiet desktop.

use std::collections::HashMap;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use super::{Caps, SessionEntry, SessionKey};

const WINDOW_TTL: Duration = Duration::from_secs(30);
const MONITOR_TTL: Duration = Duration::from_secs(60);

type Session = Arc<Mutex<SessionEntry>>;

#[derive(Debug, Default)]
pub(super) struct SessionCache {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    entries: HashMap<SessionKey, Session>,
    // Display changes invalidate backends without ending the callers' leases.
    users: HashMap<SessionKey, usize>,
    deadlines: HashMap<SessionKey, Instant>,
    reaping: bool,
}

pub(crate) struct SessionLease {
    cache: Arc<SessionCache>,
    pub(crate) key: SessionKey,
}

impl Drop for SessionLease {
    fn drop(&mut self) {
        let mut state = self.cache.state.lock();
        let users = state.users.get_mut(&self.key).expect("live session lease");
        *users -= 1;
        if *users == 0 {
            state.users.remove(&self.key);
            let retired = state.entries.remove(&self.key);
            // WGC shutdown can wait for callbacks. Keep the registry available.
            drop(state);
            drop(retired);
        }
    }
}

impl SessionCache {
    pub(super) fn lease(self: &Arc<Self>, key: SessionKey) -> SessionLease {
        let mut state = self.state.lock();
        *state.users.entry(key).or_default() += 1;
        state.deadlines.remove(&key);
        SessionLease {
            cache: Arc::clone(self),
            key,
        }
    }

    pub(super) fn peek(&self, key: &SessionKey) -> Option<Session> {
        self.state.lock().entries.get(key).cloned()
    }

    pub(super) fn acquire(self: &Arc<Self>, key: SessionKey, caps: Caps) -> Session {
        let mut state = self.state.lock();
        if !state.users.contains_key(&key) {
            let ttl = match key {
                SessionKey::Window { .. } => WINDOW_TTL,
                SessionKey::Monitor { .. } => MONITOR_TTL,
            };
            if !state.reaping {
                let cache = Arc::clone(self);
                if let Err(error) = thread::Builder::new()
                    .name("gpu-capture-idle".into())
                    .spawn(move || cache.reap())
                {
                    tracing::warn!(%error, "GPU cleanup worker unavailable, skipping preview cache");
                    return Arc::new(Mutex::new(SessionEntry::new(caps)));
                }
                state.reaping = true;
            }
            state.deadlines.insert(key, Instant::now() + ttl);
        }
        Arc::clone(
            state
                .entries
                .entry(key)
                .or_insert_with(|| Arc::new(Mutex::new(SessionEntry::new(caps)))),
        )
    }

    pub(super) fn evict(&self, key: &SessionKey) {
        let mut state = self.state.lock();
        if !state.users.contains_key(key) {
            state.deadlines.remove(key);
            let retired = state.entries.remove(key);
            drop(state);
            drop(retired);
        }
    }

    pub(super) fn clear(&self) {
        let mut state = self.state.lock();
        state.deadlines.clear();
        let retired = std::mem::take(&mut state.entries);
        drop(state);
        drop(retired);
    }

    fn reap(&self) {
        loop {
            let mut state = self.state.lock();
            let now = Instant::now();
            let retired = state.expire(now);
            let next = state.deadlines.values().min().copied();
            state.reaping = next.is_some();
            drop(state);
            drop(retired);
            let Some(next) = next else { return };
            // A new window can appear while a monitor's deadline is pending.
            // Never sleep longer than the shortest TTL, or spin on an active read.
            thread::sleep(
                next.saturating_duration_since(Instant::now())
                    .clamp(Duration::from_secs(1), WINDOW_TTL),
            );
        }
    }
}

impl State {
    fn expire(&mut self, now: Instant) -> Vec<Session> {
        let mut retired = Vec::new();
        self.deadlines.retain(|key, deadline| {
            if *deadline > now || Arc::strong_count(&self.entries[key]) > 1 {
                return true;
            }
            retired.extend(self.entries.remove(key));
            false
        });
        retired
    }
}

#[cfg(test)]
mod tests;
