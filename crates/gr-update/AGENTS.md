# AGENTS.md

`gr-update` — the app self-update flow. No Tauri, OS or network code: it drives the
ports in `gr_core::app_update` (`UpdateSource`, `InstallGate`, `UpdateStatusSink`).

- `updater.rs` — `AppUpdater`, the only type the app talks to, and the only state machine.
  `check(CheckTrigger)`, `download()` and `install()` return nothing; every result is a new
  `AppUpdateStatus`, so a caller and a window recreated after a session see the same thing.
- `status_cell.rs` — the retained status. Publishes under its lock to keep events in order.
- `progress.rs` — publishes download progress at most once per whole percent.

## Rules

- **Nothing is downloaded without a request.** The schedule only calls `check`.
- One operation runs at a time. An operation the current step does not allow is ignored.
- `CheckTrigger::Automatic` never shows `Checking` or a failure. Only `Manual` does.
- A failed or refused installation returns to `ReadyToInstall`: no second download.
- A source that installs without closing the app leaves `Installing` through a new check.
- A check is ignored once an update is downloaded, so it cannot throw the download away.
- An installation without a source uses `AppUpdater::unsupported(reason)`, not a fake source.

A new channel needs an `UpdateSource` and an arm in `gr-tauri`'s `app_update/channel.rs`.
Keep channel differences inside the source: nothing here or in the frontend's flow branches
on the channel. Tests in `tests.rs` use a fake source.
