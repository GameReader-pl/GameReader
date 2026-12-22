use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use gr_core::{
    AppUpdatePhase, AppUpdateStatus, DownloadProgress, InstallGate, InstallPermit, UpdateChannel,
    UpdateError, UpdateErrorKind, UpdateInfo, UpdateProgress, UpdateSource, UpdateStatusSink,
};

use crate::{AppUpdater, AppUpdaterDeps, CheckTrigger};

/// Answers each call with the configured result and records the call.
struct FakeSource {
    calls: Mutex<Vec<&'static str>>,
    check: Mutex<Result<Option<UpdateInfo>, UpdateError>>,
    download: Mutex<Result<(), UpdateError>>,
    install: Mutex<Result<(), UpdateError>>,
    progress: Vec<DownloadProgress>,
}

impl FakeSource {
    fn offering(version: &str) -> Self {
        Self {
            calls: Mutex::default(),
            check: Mutex::new(Ok(Some(update(version)))),
            download: Mutex::new(Ok(())),
            install: Mutex::new(Ok(())),
            progress: Vec::new(),
        }
    }

    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl UpdateSource for FakeSource {
    async fn check(&self) -> Result<Option<UpdateInfo>, UpdateError> {
        self.calls.lock().unwrap().push("check");
        self.check.lock().unwrap().clone()
    }

    async fn download(&self, progress: &dyn UpdateProgress) -> Result<(), UpdateError> {
        self.calls.lock().unwrap().push("download");
        for step in &self.progress {
            progress.report(*step);
        }
        self.download.lock().unwrap().clone()
    }

    async fn install(&self) -> Result<(), UpdateError> {
        self.calls.lock().unwrap().push("install");
        self.install.lock().unwrap().clone()
    }
}

#[derive(Default)]
struct FakeGate {
    session_active: AtomicBool,
}

#[async_trait]
impl InstallGate for FakeGate {
    async fn acquire(&self) -> Result<InstallPermit<'_>, UpdateError> {
        if self.session_active.load(Ordering::SeqCst) {
            return Err(failure(UpdateErrorKind::SessionActive));
        }
        Ok(Box::new(()))
    }
}

#[derive(Default)]
struct RecordingSink(Mutex<Vec<AppUpdateStatus>>);

impl RecordingSink {
    fn phases(&self) -> Vec<AppUpdatePhase> {
        let statuses = self.0.lock().unwrap();
        statuses.iter().map(|status| status.phase.clone()).collect()
    }
}

impl UpdateStatusSink for RecordingSink {
    fn publish(&self, status: &AppUpdateStatus) {
        self.0.lock().unwrap().push(status.clone());
    }
}

struct Rig {
    source: Arc<FakeSource>,
    gate: Arc<FakeGate>,
    sink: Arc<RecordingSink>,
    updater: AppUpdater,
}

impl Rig {
    fn new(source: FakeSource) -> Self {
        let source = Arc::new(source);
        let gate = Arc::new(FakeGate::default());
        let sink = Arc::new(RecordingSink::default());
        let updater = AppUpdater::new(AppUpdaterDeps {
            channel: UpdateChannel::Installer,
            current_version: "2.1.0".to_owned(),
            source: source.clone(),
            gate: gate.clone(),
            sink: sink.clone(),
        });
        Self {
            source,
            gate,
            sink,
            updater,
        }
    }

    async fn ready_to_install(source: FakeSource) -> Self {
        let rig = Self::new(source);
        rig.updater.check(CheckTrigger::Manual).await;
        rig.updater.download().await;
        rig
    }

    fn phase(&self) -> AppUpdatePhase {
        self.updater.status().phase
    }

    fn error_kind(&self) -> Option<UpdateErrorKind> {
        self.updater.status().last_error.map(|error| error.kind)
    }
}

fn update(version: &str) -> UpdateInfo {
    UpdateInfo {
        version: Some(version.to_owned()),
        ..UpdateInfo::default()
    }
}

fn failure(kind: UpdateErrorKind) -> UpdateError {
    UpdateError::new(kind, "test failure")
}

fn available(version: &str) -> AppUpdatePhase {
    AppUpdatePhase::Available {
        update: update(version),
    }
}

fn ready(version: &str) -> AppUpdatePhase {
    AppUpdatePhase::ReadyToInstall {
        update: update(version),
    }
}

#[tokio::test]
async fn a_check_never_downloads() {
    let rig = Rig::new(FakeSource::offering("2.2.0"));

    rig.updater.check(CheckTrigger::Automatic).await;

    assert_eq!(rig.phase(), available("2.2.0"));
    assert_eq!(rig.source.calls(), ["check"]);
}

#[tokio::test]
async fn the_full_flow_publishes_every_step_in_order() {
    let rig = Rig::ready_to_install(FakeSource::offering("2.2.0")).await;
    *rig.source.check.lock().unwrap() = Ok(None);
    rig.updater.install().await;

    let update = update("2.2.0");
    assert_eq!(
        rig.sink.phases(),
        [
            AppUpdatePhase::Checking,
            available("2.2.0"),
            AppUpdatePhase::Downloading {
                update: update.clone(),
                downloaded: 0,
                total: None,
            },
            ready("2.2.0"),
            AppUpdatePhase::Installing { update },
            AppUpdatePhase::Idle,
            AppUpdatePhase::Checking,
            AppUpdatePhase::UpToDate,
        ]
    );
    assert_eq!(
        rig.source.calls(),
        ["check", "download", "install", "check"]
    );
}

#[tokio::test]
async fn an_installation_that_leaves_the_app_running_can_be_repeated() {
    let rig = Rig::ready_to_install(FakeSource::offering("2.2.0")).await;

    rig.updater.install().await;
    assert_eq!(rig.phase(), available("2.2.0"));

    *rig.source.check.lock().unwrap() = Err(failure(UpdateErrorKind::Network));
    rig.updater.download().await;
    rig.updater.install().await;
    assert_eq!(rig.phase(), AppUpdatePhase::Idle);
    assert_eq!(rig.error_kind(), Some(UpdateErrorKind::Network));
}

#[tokio::test]
async fn an_automatic_check_shows_neither_progress_nor_failure() {
    let rig = Rig::new(FakeSource::offering("2.2.0"));
    *rig.source.check.lock().unwrap() = Err(failure(UpdateErrorKind::NotPublished));

    rig.updater.check(CheckTrigger::Automatic).await;

    assert_eq!(rig.phase(), AppUpdatePhase::Idle);
    assert_eq!(rig.error_kind(), None);
    assert!(rig.sink.phases().is_empty());
}

#[tokio::test]
async fn a_manual_check_shows_its_failure_until_the_next_one() {
    let rig = Rig::new(FakeSource::offering("2.2.0"));
    *rig.source.check.lock().unwrap() = Err(failure(UpdateErrorKind::Network));
    rig.updater.check(CheckTrigger::Manual).await;
    assert_eq!(rig.phase(), AppUpdatePhase::Idle);
    assert_eq!(rig.error_kind(), Some(UpdateErrorKind::Network));

    *rig.source.check.lock().unwrap() = Ok(None);
    rig.updater.check(CheckTrigger::Manual).await;
    assert_eq!(rig.phase(), AppUpdatePhase::UpToDate);
    assert_eq!(rig.error_kind(), None);
}

#[tokio::test]
async fn a_failed_check_keeps_the_update_found_before() {
    let rig = Rig::new(FakeSource::offering("2.2.0"));
    rig.updater.check(CheckTrigger::Automatic).await;
    *rig.source.check.lock().unwrap() = Err(failure(UpdateErrorKind::Network));

    rig.updater.check(CheckTrigger::Manual).await;

    assert_eq!(rig.phase(), available("2.2.0"));
}

#[tokio::test]
async fn a_downloaded_update_is_not_discarded_by_another_check() {
    let rig = Rig::ready_to_install(FakeSource::offering("2.2.0")).await;
    *rig.source.check.lock().unwrap() = Ok(None);

    rig.updater.check(CheckTrigger::Automatic).await;
    rig.updater.check(CheckTrigger::Manual).await;

    assert_eq!(rig.phase(), ready("2.2.0"));
    assert_eq!(rig.source.calls(), ["check", "download"]);
}

#[tokio::test]
async fn steps_out_of_order_are_ignored() {
    let rig = Rig::new(FakeSource::offering("2.2.0"));

    rig.updater.download().await;
    rig.updater.install().await;
    assert!(rig.source.calls().is_empty());

    rig.updater.check(CheckTrigger::Manual).await;
    rig.updater.install().await;
    assert_eq!(rig.source.calls(), ["check"]);
}

#[tokio::test]
async fn a_failed_download_returns_to_the_offer() {
    let rig = Rig::new(FakeSource::offering("2.2.0"));
    *rig.source.download.lock().unwrap() = Err(failure(UpdateErrorKind::Signature));

    rig.updater.check(CheckTrigger::Manual).await;
    rig.updater.download().await;

    assert_eq!(rig.phase(), available("2.2.0"));
    assert_eq!(rig.error_kind(), Some(UpdateErrorKind::Signature));
}

#[tokio::test]
async fn a_declined_prompt_keeps_the_download_for_another_try() {
    let rig = Rig::ready_to_install(FakeSource::offering("2.2.0")).await;
    *rig.source.install.lock().unwrap() = Err(failure(UpdateErrorKind::Cancelled));
    rig.updater.install().await;
    assert_eq!(rig.phase(), ready("2.2.0"));
    assert_eq!(rig.error_kind(), Some(UpdateErrorKind::Cancelled));

    *rig.source.install.lock().unwrap() = Ok(());
    rig.updater.install().await;
    assert_eq!(
        rig.source.calls(),
        ["check", "download", "install", "install", "check"]
    );
}

#[tokio::test]
async fn an_active_session_refuses_the_installation() {
    let rig = Rig::ready_to_install(FakeSource::offering("2.2.0")).await;
    rig.gate.session_active.store(true, Ordering::SeqCst);

    rig.updater.install().await;

    assert_eq!(rig.phase(), ready("2.2.0"));
    assert_eq!(rig.error_kind(), Some(UpdateErrorKind::SessionActive));
    assert!(!rig.source.calls().contains(&"install"));
}

#[tokio::test]
async fn progress_is_published_once_per_percent() {
    let mut source = FakeSource::offering("2.2.0");
    source.progress = (1..=1000)
        .map(|downloaded| DownloadProgress {
            downloaded,
            total: Some(1000),
        })
        .collect();
    let rig = Rig::ready_to_install(source).await;

    let published: Vec<u64> = rig
        .sink
        .phases()
        .into_iter()
        .filter_map(|phase| match phase {
            AppUpdatePhase::Downloading { downloaded, .. } => Some(downloaded),
            _ => None,
        })
        .collect();

    // The initial zero, the first chunk (still 0 %), then 1 % to 100 %.
    assert_eq!(published.len(), 102);
    assert_eq!(published.last(), Some(&1000));
}

#[tokio::test]
async fn progress_without_a_size_is_published_per_megabyte() {
    const MIB: u64 = 1024 * 1024;
    let mut source = FakeSource::offering("2.2.0");
    source.progress = (1..=8)
        .map(|quarter| DownloadProgress {
            downloaded: quarter * MIB / 4,
            total: None,
        })
        .collect();
    let rig = Rig::ready_to_install(source).await;

    let downloads = rig
        .sink
        .phases()
        .into_iter()
        .filter(|phase| matches!(phase, AppUpdatePhase::Downloading { .. }))
        .count();
    assert_eq!(downloads, 4, "initial, first chunk, 1 MiB and 2 MiB");
}

#[tokio::test]
async fn an_unsupported_installation_explains_itself_and_does_nothing() {
    let updater = AppUpdater::unsupported("installed from an MSI", "2.1.0");

    updater.check(CheckTrigger::Manual).await;
    updater.download().await;
    updater.install().await;

    assert!(!updater.is_supported());
    assert_eq!(
        updater.status(),
        AppUpdateStatus::idle(
            UpdateChannel::Unsupported {
                reason: "installed from an MSI".to_owned()
            },
            "2.1.0"
        )
    );
}
