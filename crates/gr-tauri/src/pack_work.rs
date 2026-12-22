use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Tracks operations on pack files that would leave broken data behind if the
/// process ended in the middle, such as a library move or a pack import.
///
/// Every command doing such work holds [`PackWork::begin`] until it is done,
/// including the database write that belongs to it.
#[derive(Debug, Default)]
pub(crate) struct PackWork(RwLock<()>);

impl PackWork {
    /// Marks one operation as running until the guard is dropped. Operations do
    /// not exclude each other, but a new one waits while work is blocked.
    pub(crate) async fn begin(&self) -> RwLockReadGuard<'_, ()> {
        self.0.read().await
    }

    /// Keeps new operations from starting until the guard is dropped, or returns
    /// `None` when one is running.
    pub(crate) fn try_block(&self) -> Option<RwLockWriteGuard<'_, ()>> {
        self.0.try_write().ok()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time;

    use super::*;

    #[tokio::test]
    async fn running_operations_prevent_a_block() {
        let work = PackWork::default();
        let first = work.begin().await;
        let second = work.begin().await;

        drop(first);
        assert!(work.try_block().is_none(), "one operation is still running");
        drop(second);
        assert!(work.try_block().is_some());
    }

    #[tokio::test]
    async fn a_new_operation_waits_until_the_block_is_lifted() {
        const SHORT: Duration = Duration::from_millis(20);
        let work = PackWork::default();
        let block = work.try_block().expect("nothing is running");

        assert!(time::timeout(SHORT, work.begin()).await.is_err());
        drop(block);
        assert!(time::timeout(SHORT, work.begin()).await.is_ok());
    }
}
