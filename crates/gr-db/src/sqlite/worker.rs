//! One dedicated SQLite connection, one bounded request queue.
//!
//! The worker owns the `rusqlite::Connection`; callers only send owned
//! closures and await owned results. The queue initially holds 32 operations.
//! A send that was accepted is always executed even if its caller drops the
//! reply future (cancellation), which is what makes accepted writes atomic.
//!
//! Shutdown is a shared, cancellation-independent operation:
//!
//! 1. The first close caller flips the admission gate and starts a detached
//!    close driver. Cancelling that caller can no longer abandon the close.
//! 2. The driver enqueues the shutdown sentinel after every already-admitted
//!    job, waits for the worker to checkpoint and exit, joins it, and
//!    publishes the result. Every close caller - including later ones - awaits
//!    the same completion, so no clone can report success before the real
//!    drain/checkpoint/join has finished or hide its failure.
//!
//! Admission reserves a queue slot first and sends while holding the same
//! admission gate that shutdown uses to flip `closed`. A job that was
//! accepted is therefore always in front of the shutdown sentinel, and no new
//! job can be accepted after it.

use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use rusqlite::Connection;
use tokio::sync::{mpsc, oneshot, watch};

use crate::error::DbError;
use crate::sqlite::pragmas;

/// Initial bounded queue capacity from the VUX-34 scope.
pub(crate) const QUEUE_CAPACITY: usize = 32;

/// A queued operation. The closure is `'static + Send` and produces no result
/// itself; the caller's reply sender is moved inside it. This keeps every job
/// and result owned across the worker boundary.
type Job = Box<dyn FnOnce(&mut Connection) + Send + 'static>;

enum Command {
    Run(Job),
    Shutdown(oneshot::Sender<Result<(), DbError>>),
}

/// The close result shared by every caller.
///
/// `DbError` is not `Clone` (it carries I/O and SQLite sources), so the close
/// driver stores this small cloneable description and each caller rebuilds
/// its own typed error.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ShutdownFailure {
    Checkpoint { message: String },
    WorkerStopped,
    WorkerPanicked,
    SpawnFailed { message: String },
}

impl ShutdownFailure {
    fn from_checkpoint(error: DbError) -> Self {
        match error {
            DbError::Checkpoint { message } => Self::Checkpoint { message },
            other => Self::Checkpoint {
                message: other.to_string(),
            },
        }
    }

    fn into_error(self) -> DbError {
        match self {
            Self::Checkpoint { message } => DbError::Checkpoint { message },
            Self::WorkerStopped => DbError::WorkerUnavailable(
                "SQLite worker stopped before completing shutdown".to_owned(),
            ),
            Self::WorkerPanicked => DbError::WorkerUnavailable(
                "SQLite worker panicked; database is unavailable".to_owned(),
            ),
            Self::SpawnFailed { message } => DbError::WorkerUnavailable(format!(
                "could not start the SQLite shutdown driver: {message}"
            )),
        }
    }
}

/// Admission gate plus the shared close completion installed by the first
/// close caller.
#[derive(Debug, Default)]
struct AdmissionState {
    closed: bool,
    completion: Option<watch::Receiver<Option<Result<(), ShutdownFailure>>>>,
}

#[derive(Debug)]
pub(crate) struct WorkerHandle {
    sender: mpsc::Sender<Command>,
    admission: Mutex<AdmissionState>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl WorkerHandle {
    fn admission(&self) -> std::sync::MutexGuard<'_, AdmissionState> {
        self.admission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn is_closed(&self) -> bool {
        self.admission().closed
    }
}

/// Starts a worker and waits for its connection/bootstrap step to finish.
///
/// A startup error is returned before any `WorkerHandle` is exposed. A panic
/// in the startup closure closes the ready channel and becomes
/// [`DbError::WorkerUnavailable`]; there is no `catch_unwind` correctness
/// path.
pub(crate) async fn spawn<F>(startup: F) -> Result<Arc<WorkerHandle>, DbError>
where
    F: FnOnce() -> Result<Connection, DbError> + Send + 'static,
{
    let (sender, mut receiver) = mpsc::channel(QUEUE_CAPACITY);
    let (ready_tx, ready_rx) = oneshot::channel();
    let join = thread::Builder::new()
        .name("gr-db-sqlite".to_owned())
        .spawn(move || {
            let mut connection = match startup() {
                Ok(connection) => connection,
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                    return;
                }
            };
            if ready_tx.send(Ok(())).is_err() {
                return;
            }
            while let Some(command) = receiver.blocking_recv() {
                match command {
                    Command::Run(job) => job(&mut connection),
                    Command::Shutdown(reply) => {
                        let result = pragmas::checkpoint(&connection);
                        let _ = reply.send(result);
                        break;
                    }
                }
            }
            drop(connection);
        })
        .map_err(|error| {
            DbError::WorkerUnavailable(format!("could not start SQLite worker thread: {error}"))
        })?;

    match ready_rx.await {
        Ok(Ok(())) => Ok(Arc::new(WorkerHandle {
            sender,
            admission: Mutex::new(AdmissionState::default()),
            join: Mutex::new(Some(join)),
        })),
        Ok(Err(error)) => {
            // The thread already returned after reporting its startup error.
            let _ = join.join();
            Err(error)
        }
        Err(_) => {
            let _ = join.join();
            Err(DbError::WorkerUnavailable(
                "SQLite worker stopped during startup".to_owned(),
            ))
        }
    }
}

/// Sends one owned operation and awaits its owned result.
pub(crate) async fn run<T, F>(worker: &WorkerHandle, operation: F) -> Result<T, DbError>
where
    T: Send + 'static,
    F: FnOnce(&mut Connection) -> Result<T, DbError> + Send + 'static,
{
    // Fast path: do not reserve a queue slot after an explicit close.
    if worker.is_closed() {
        return Err(DbError::WorkerClosed);
    }
    let (reply, result) = oneshot::channel();
    let job: Job = Box::new(move |connection| {
        // The caller may have been cancelled while this job was queued or
        // running. The operation still completes; a closed reply channel is
        // not an error on the worker side.
        let _ = reply.send(operation(connection));
    });
    // Reserve capacity before taking the admission gate: `reserve().await` may
    // wait for the worker to drain, and the gate must stay available for
    // shutdown during that wait. The permit's `send` is synchronous, so the
    // gate is never held across an await.
    let permit = match worker.sender.reserve().await {
        Ok(permit) => permit,
        Err(_) => {
            return Err(if worker.is_closed() {
                DbError::WorkerClosed
            } else {
                DbError::WorkerUnavailable("worker thread stopped".to_owned())
            });
        }
    };
    {
        let admission = worker.admission();
        if admission.closed {
            return Err(DbError::WorkerClosed);
        }
        // Holding the gate across the non-blocking send serializes this
        // admission with shutdown's `closed = true`. Shutdown sends the
        // sentinel only after this guard is released, so an accepted job can
        // never land behind it.
        permit.send(Command::Run(job));
    }
    result.await.map_err(|_| {
        DbError::WorkerUnavailable("worker thread stopped before replying".to_owned())
    })?
}

/// Stops admission, drains accepted work, checkpoints, closes the connection
/// and joins the worker.
///
/// The first caller starts a detached close driver; later callers (and a
/// cancelled first caller) await the same completion. The driver itself runs
/// on a plain OS thread, so it does not depend on the async runtime or on any
/// caller future still being polled. Joining therefore never blocks a Tokio
/// worker or the UI thread.
pub(crate) async fn shutdown(worker: &Arc<WorkerHandle>) -> Result<(), DbError> {
    let mut completion = {
        let mut admission = worker.admission();
        if admission.closed {
            admission
                .completion
                .as_ref()
                .cloned()
                .expect("a closed worker always has a completion receiver")
        } else {
            admission.closed = true;
            let (completion_tx, completion_rx) = watch::channel(None);
            admission.completion = Some(completion_rx.clone());
            let worker_for_driver = Arc::clone(worker);
            let sender = worker.sender.clone();
            let driver_tx = completion_tx.clone();
            match thread::Builder::new()
                .name("gr-db-sqlite-close".to_owned())
                .spawn(move || {
                    let outcome = drive_shutdown(&worker_for_driver, sender);
                    let _ = driver_tx.send(Some(outcome));
                }) {
                Ok(_) => {}
                Err(error) => {
                    // The worker never receives its sentinel. Admission stays
                    // closed and the thread exits when the remaining handles
                    // drop; every close caller observes this failure.
                    let _ = completion_tx.send(Some(Err(ShutdownFailure::SpawnFailed {
                        message: error.to_string(),
                    })));
                }
            }
            completion_rx
        }
    };

    loop {
        let outcome = completion.borrow_and_update().clone();
        if let Some(outcome) = outcome {
            return outcome.map_err(ShutdownFailure::into_error);
        }
        if completion.changed().await.is_err() {
            return Err(DbError::WorkerUnavailable(
                "SQLite shutdown completion was dropped without a result".to_owned(),
            ));
        }
    }
}

/// Runs on the dedicated close thread. It first enqueues the shutdown
/// sentinel (after any job admitted before the gate closed), then waits for
/// the worker to checkpoint and exit, and finally joins it.
fn drive_shutdown(
    worker: &WorkerHandle,
    sender: mpsc::Sender<Command>,
) -> Result<(), ShutdownFailure> {
    let (reply, result) = oneshot::channel();
    let checkpoint = match sender.blocking_send(Command::Shutdown(reply)) {
        Ok(()) => match result.blocking_recv() {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(ShutdownFailure::from_checkpoint(error)),
            Err(_) => Err(ShutdownFailure::WorkerStopped),
        },
        Err(_) => Err(ShutdownFailure::WorkerStopped),
    };

    let join = worker
        .join
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    let joined = match join {
        Some(join) => join.join().map_err(|_| ShutdownFailure::WorkerPanicked),
        None => Ok(()),
    };

    // A panic is the more useful cause when both fail: it explains why the
    // shutdown sentinel could not be delivered. The connection is closed and
    // the thread is joined either way.
    joined.and(checkpoint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc as std_mpsc;
    use std::time::Duration;

    fn memory_worker() -> Arc<WorkerHandle> {
        let startup = || {
            let connection = Connection::open_in_memory()?;
            pragmas::configure(&connection, true)?;
            Ok(connection)
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(spawn(startup))
            .expect("worker")
    }

    fn close_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
    }

    fn wait_until_closed(worker: &WorkerHandle) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !worker.is_closed() {
            assert!(
                std::time::Instant::now() < deadline,
                "shutdown did not start"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn queue_refuses_work_beyond_thirty_two_operations() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let worker = memory_worker();
        let (started_tx, started_rx) = std_mpsc::channel();
        let (release_tx, release_rx) = std_mpsc::channel::<()>();
        worker
            .sender
            .try_send(Command::Run(Box::new(move |_| {
                let _ = started_tx.send(());
                let _ = release_rx.recv();
            })))
            .expect("blocking job admitted");
        started_rx.recv().expect("worker started");

        for _ in 0..QUEUE_CAPACITY {
            worker
                .sender
                .try_send(Command::Run(Box::new(|_| {})))
                .expect("queue slot");
        }
        match worker.sender.try_send(Command::Run(Box::new(|_| {}))) {
            Err(mpsc::error::TrySendError::Full(_)) => {}
            other => panic!("expected full queue, got {other:?}"),
        }
        release_tx.send(()).unwrap();
        runtime.block_on(shutdown(&worker)).expect("shutdown");
    }

    #[test]
    fn accepted_write_finishes_after_the_caller_is_cancelled() {
        let runtime = close_runtime();
        let worker = memory_worker();
        let (started_tx, started_rx) = std_mpsc::channel();
        let (release_tx, release_rx) = std_mpsc::channel::<()>();
        let (finished_tx, finished_rx) = std_mpsc::channel();
        let worker_for_task = worker.clone();
        let task = runtime.spawn(async move {
            run(&worker_for_task, move |connection| {
                connection.execute_batch(
                    "CREATE TABLE settings (\
                        id TEXT PRIMARY KEY NOT NULL, doc TEXT NOT NULL)",
                )?;
                let tx = connection.transaction()?;
                tx.execute(
                    "INSERT INTO settings (id, doc) VALUES (?1, ?2)",
                    rusqlite::params![
                        "system",
                        r#"{"category":"system","value_json":"{}","updated_at":"x"}"#
                    ],
                )?;
                let _ = started_tx.send(());
                let _ = release_rx.recv();
                tx.commit()?;
                let _ = finished_tx.send(());
                Ok(())
            })
            .await
        });
        started_rx.recv().expect("write started");
        task.abort();
        release_tx.send(()).unwrap();
        finished_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("accepted write completed");

        // The table was created for this test through a raw schema statement.
        let count = runtime
            .block_on(run(&worker, |connection| {
                let count: i64 =
                    connection.query_row("SELECT count(*) FROM settings", [], |row| row.get(0))?;
                Ok(count)
            }))
            .expect("count");
        assert_eq!(count, 1);
        runtime.block_on(shutdown(&worker)).expect("shutdown");
    }

    #[test]
    fn cancelled_close_with_a_full_queue_still_drains_and_joins() {
        let runtime = close_runtime();
        let worker = memory_worker();
        let (started_tx, started_rx) = std_mpsc::channel();
        let (release_tx, release_rx) = std_mpsc::channel::<()>();
        let executed = Arc::new(AtomicUsize::new(0));

        let blocking_worker = worker.clone();
        let blocking_job = runtime.spawn(async move {
            run(&blocking_worker, move |_| {
                let _ = started_tx.send(());
                let _ = release_rx.recv();
                Ok(())
            })
            .await
        });
        started_rx.recv().expect("worker busy");

        // Fill the bounded queue behind the blocked operation. These jobs were
        // admitted before close, so shutdown must drain every one of them.
        for _ in 0..QUEUE_CAPACITY {
            let executed = Arc::clone(&executed);
            worker
                .sender
                .try_send(Command::Run(Box::new(move |_| {
                    executed.fetch_add(1, Ordering::SeqCst);
                })))
                .expect("queue slot");
        }

        let close_worker = worker.clone();
        let close_task = runtime.spawn(async move { shutdown(&close_worker).await });
        // Once `closed` is visible, the close driver exists but is blocked
        // behind the full queue. Cancel the caller that started it.
        wait_until_closed(&worker);
        close_task.abort();

        release_tx.send(()).unwrap();
        runtime
            .block_on(blocking_job)
            .expect("blocking job task")
            .expect("blocking job");

        // A later close must not return Ok early: it awaits the actual drain,
        // checkpoint and join started by the cancelled caller.
        runtime
            .block_on(shutdown(&worker))
            .expect("later close observes completion");
        assert_eq!(executed.load(Ordering::SeqCst), QUEUE_CAPACITY);
    }

    #[test]
    fn simultaneous_closes_share_one_completion() {
        let runtime = close_runtime();
        let worker = memory_worker();
        let (started_tx, started_rx) = std_mpsc::channel();
        let (release_tx, release_rx) = std_mpsc::channel::<()>();

        let blocking_worker = worker.clone();
        let blocking_job = runtime.spawn(async move {
            run(&blocking_worker, move |_| {
                let _ = started_tx.send(());
                let _ = release_rx.recv();
                Ok(())
            })
            .await
        });
        started_rx.recv().expect("worker busy");

        let first_worker = worker.clone();
        let first = runtime.spawn(async move { shutdown(&first_worker).await });
        wait_until_closed(&worker);
        let second_worker = worker.clone();
        let second = runtime.spawn(async move { shutdown(&second_worker).await });

        // Neither close may complete while accepted work is still draining.
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            !first.is_finished(),
            "first close returned before the drain"
        );
        assert!(
            !second.is_finished(),
            "second close returned before the drain"
        );

        release_tx.send(()).unwrap();
        runtime
            .block_on(blocking_job)
            .expect("blocking job task")
            .expect("blocking job");
        let (first, second) = runtime.block_on(async { tokio::join!(first, second) });
        first.expect("first close task").expect("first close");
        second.expect("second close task").expect("second close");

        // The shared completion is retained for every later caller.
        runtime
            .block_on(shutdown(&worker))
            .expect("third close observes the same result");
    }

    #[test]
    fn worker_panic_while_close_drains_is_reported_to_every_caller() {
        let runtime = close_runtime();
        let worker = memory_worker();
        let (started_tx, started_rx) = std_mpsc::channel();
        let (release_tx, release_rx) = std_mpsc::channel::<()>();

        let blocking_worker = worker.clone();
        let job = runtime.spawn(async move {
            run::<(), _>(&blocking_worker, move |_| {
                let _ = started_tx.send(());
                let _ = release_rx.recv();
                panic!("injected worker panic during close");
            })
            .await
        });
        started_rx.recv().expect("worker busy");

        // Both close callers start while the panicking job is still running.
        let first_worker = worker.clone();
        let first = runtime.spawn(async move { shutdown(&first_worker).await });
        wait_until_closed(&worker);
        let second_worker = worker.clone();
        let second = runtime.spawn(async move { shutdown(&second_worker).await });

        release_tx.send(()).unwrap();
        let job = runtime.block_on(job).expect("job task");
        assert!(
            matches!(job, Err(DbError::WorkerUnavailable(_))),
            "the cancelled reply of a panicking job is a worker failure, got {job:?}"
        );
        let (first, second) = runtime.block_on(async { tokio::join!(first, second) });
        let first = first.expect("first close task").expect_err("worker panic");
        let second = second
            .expect("second close task")
            .expect_err("worker panic");
        assert!(matches!(first, DbError::WorkerUnavailable(_)), "{first}");
        assert!(matches!(second, DbError::WorkerUnavailable(_)), "{second}");
    }

    #[test]
    fn worker_failure_is_reported_to_every_close_caller() {
        let runtime = close_runtime();
        let worker = memory_worker();
        worker
            .sender
            .try_send(Command::Run(Box::new(|_| panic!("injected worker panic"))))
            .expect("panicking job admitted");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !worker.sender.is_closed() {
            assert!(std::time::Instant::now() < deadline, "worker did not panic");
            std::thread::yield_now();
        }

        let first_worker = worker.clone();
        let first = runtime.spawn(async move { shutdown(&first_worker).await });
        let second_worker = worker.clone();
        let second = runtime.spawn(async move { shutdown(&second_worker).await });
        let (first, second) = runtime.block_on(async { tokio::join!(first, second) });
        let first = first.expect("first close task").expect_err("worker panic");
        let second = second
            .expect("second close task")
            .expect_err("worker panic");
        assert!(matches!(first, DbError::WorkerUnavailable(_)), "{first}");
        assert!(matches!(second, DbError::WorkerUnavailable(_)), "{second}");

        // Even a much later caller observes the stored failure, never Ok.
        let error = runtime
            .block_on(shutdown(&worker))
            .expect_err("third close must report the same failure");
        assert!(matches!(error, DbError::WorkerUnavailable(_)), "{error}");
    }

    #[test]
    fn admission_races_never_lose_an_accepted_job() {
        let runtime = close_runtime();
        let worker = memory_worker();
        let executed = Arc::new(AtomicUsize::new(0));
        let accepted = Arc::new(AtomicUsize::new(0));

        let mut runs = Vec::new();
        for _ in 0..256 {
            let run_worker = worker.clone();
            let executed = Arc::clone(&executed);
            let accepted = Arc::clone(&accepted);
            runs.push(runtime.spawn(async move {
                let result = run(&run_worker, move |_| {
                    executed.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
                .await;
                if result.is_ok() {
                    accepted.fetch_add(1, Ordering::SeqCst);
                }
                result
            }));
        }
        let close_worker = worker.clone();
        let close = runtime.spawn(async move {
            // Yield once so the race is not trivially "close before every run".
            tokio::task::yield_now().await;
            shutdown(&close_worker).await
        });

        let mut closed_runs = 0;
        for run in runs {
            match runtime.block_on(run).expect("run task") {
                Ok(()) => {}
                Err(DbError::WorkerClosed) => closed_runs += 1,
                Err(error) => panic!("unexpected admission error: {error}"),
            }
        }
        runtime.block_on(close).expect("close task").expect("close");
        assert_eq!(
            executed.load(Ordering::SeqCst),
            accepted.load(Ordering::SeqCst)
        );
        assert_eq!(
            accepted.load(Ordering::SeqCst) + closed_runs,
            256,
            "every caller either ran or was cleanly refused"
        );
    }

    #[test]
    fn a_run_waiting_for_a_slot_is_refused_after_shutdown_starts() {
        let runtime = close_runtime();
        let worker = memory_worker();
        let (started_tx, started_rx) = std_mpsc::channel();
        let (release_tx, release_rx) = std_mpsc::channel::<()>();

        let blocking_worker = worker.clone();
        let blocking_job = runtime.spawn(async move {
            run(&blocking_worker, move |_| {
                let _ = started_tx.send(());
                let _ = release_rx.recv();
                Ok(())
            })
            .await
        });
        started_rx.recv().expect("worker busy");
        for _ in 0..QUEUE_CAPACITY {
            worker
                .sender
                .try_send(Command::Run(Box::new(|_| {})))
                .expect("queue slot");
        }

        // This run cannot send yet: the queue is full. It is suspended in
        // `reserve()` before it can touch the admission gate.
        let (job_tx, job_rx) = std_mpsc::channel();
        let waiting_worker = worker.clone();
        let waiting = runtime.spawn(async move {
            run(&waiting_worker, move |_| {
                let _ = job_tx.send(());
                Ok(())
            })
            .await
        });

        let close_worker = worker.clone();
        let close = runtime.spawn(async move { shutdown(&close_worker).await });
        wait_until_closed(&worker);

        // Freeing the slot must not admit the suspended run after shutdown
        // started. Its permit is dropped while `closed` is visible, so no job
        // can land behind the shutdown sentinel.
        release_tx.send(()).unwrap();
        runtime
            .block_on(blocking_job)
            .expect("blocking job task")
            .expect("blocking job");
        let result = runtime.block_on(waiting).expect("waiting run task");
        assert!(
            matches!(result, Err(DbError::WorkerClosed)),
            "a run that lost the admission race must be refused, got {result:?}"
        );
        assert!(
            job_rx.try_recv().is_err(),
            "the refused job must never execute"
        );
        runtime.block_on(close).expect("close task").expect("close");
    }

    #[test]
    fn shutdown_drains_an_accepted_operation_and_rejects_new_work() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let worker = memory_worker();
        let (executed_tx, executed_rx) = std_mpsc::channel();
        worker
            .sender
            .try_send(Command::Run(Box::new(move |connection| {
                let _ = connection.execute_batch("CREATE TABLE drained (id INTEGER)");
                let _ = executed_tx.send(());
            })))
            .expect("job queued");
        runtime.block_on(shutdown(&worker)).expect("shutdown");
        executed_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("queued operation drained");
        let error = runtime
            .block_on(run(&worker, |_| Ok(())))
            .expect_err("closed worker");
        assert!(matches!(error, DbError::WorkerClosed));
    }

    #[test]
    fn dropping_the_last_handle_drains_queued_work() {
        let worker = memory_worker();
        let (executed_tx, executed_rx) = std_mpsc::channel();
        worker
            .sender
            .try_send(Command::Run(Box::new(move |_| {
                let _ = executed_tx.send(());
            })))
            .expect("queued job");
        // Drop is the no-explicit-close path; the worker exits only after the
        // channel closes, so the accepted job still runs.
        drop(worker);
        executed_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("queued job drained before worker exit");
    }

    #[test]
    fn startup_error_is_typed_and_does_not_expose_a_worker() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let error = runtime
            .block_on(spawn(|| {
                Err(DbError::NewerSchema {
                    found: 9,
                    supported: 1,
                })
            }))
            .expect_err("startup error");
        assert!(matches!(error, DbError::NewerSchema { found: 9, .. }));
    }

    #[test]
    fn the_memory_worker_test_uses_the_real_database() {
        // Keep the helper's in-memory connection honest: it must answer a
        // trivial query through the queue.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let worker = memory_worker();
        let value = runtime
            .block_on(run(&worker, |connection| {
                let value: i64 = connection.query_row("SELECT 1", [], |row| row.get(0))?;
                Ok(value)
            }))
            .expect("query");
        assert_eq!(value, 1);
        runtime.block_on(shutdown(&worker)).expect("shutdown");
    }
}
