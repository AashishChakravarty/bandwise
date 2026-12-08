//! Updates from the project's GitHub Releases. Each one is signed, and the app installs only what the
//! public key in `tauri.conf.json` verifies. A check runs on request; with "Update automatically" on,
//! one also runs shortly after launch and once a day, and installs what it finds.

use std::sync::Arc;
use std::time::Duration;

use tauri::AppHandle;
use tauri_plugin_updater::UpdaterExt;

use crate::{AppState, lock};

const FIRST_CHECK: Duration = Duration::from_secs(60);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 3600);

fn failed(error: tauri_plugin_updater::Error) -> String {
    format!("Could not check for updates: {error}")
}

/// The newer version on offer, if there is one. No published release at all counts as none.
pub async fn available(app: &AppHandle) -> Result<Option<String>, String> {
    match app.updater().map_err(failed)?.check().await {
        Ok(update) => Ok(update.map(|update| update.version)),
        Err(tauri_plugin_updater::Error::ReleaseNotFound) => Ok(None),
        Err(error) => Err(failed(error)),
    }
}

/// Downloads and installs the newer version, if there is one, and returns it. The new version runs
/// from the next start; on Windows the installer closes the app and starts it again itself.
pub async fn install(app: &AppHandle) -> Result<Option<String>, String> {
    let Some(update) = app
        .updater()
        .map_err(failed)?
        .check()
        .await
        .map_err(failed)?
    else {
        return Ok(None);
    };
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|error| format!("Could not install the update: {error}"))?;
    Ok(Some(update.version))
}

/// Checks shortly after launch and then daily, installing a newer version while "Update
/// automatically" is on. A failed check is tried again the next day; it is not worth a warning.
pub fn watch(app: AppHandle, state: Arc<AppState>) {
    std::thread::spawn(move || {
        let mut installed = None;
        std::thread::sleep(FIRST_CHECK);
        loop {
            if lock(&state.settings).auto_update {
                let offered = tauri::async_runtime::block_on(available(&app));
                // The running copy stays on the old version until it restarts: install each version once.
                if let Ok(Some(version)) = offered
                    && installed.as_ref() != Some(&version)
                    && tauri::async_runtime::block_on(install(&app)).is_ok()
                {
                    installed = Some(version);
                }
            }
            std::thread::sleep(CHECK_INTERVAL);
        }
    });
}
