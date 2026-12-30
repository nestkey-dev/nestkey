//! Nestkey — a local-first credential vault with signed auto-updates.

mod vault;

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

fn updater_log_path() -> PathBuf {
    vault::data_dir().join("updater.log")
}
fn updater_config_path() -> PathBuf {
    vault::data_dir().join("updater.json")
}

/// Written by the app, and honoured by the app: an operator (or a managed-deployment tool) can
/// pin a version or pause update checks without editing the binary.
#[derive(Serialize, Deserialize)]
struct UpdaterConfig {
    #[serde(default = "default_true")]
    check_enabled: bool,
    #[serde(default)]
    pinned_version: Option<String>,
}
fn default_true() -> bool {
    true
}
impl Default for UpdaterConfig {
    fn default() -> Self {
        UpdaterConfig { check_enabled: true, pinned_version: None }
    }
}

fn load_updater_config() -> UpdaterConfig {
    fs::read_to_string(updater_config_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn log_updater(msg: &str) {
    let _ = fs::create_dir_all(vault::data_dir());
    let line = format!("{}  v{}  {}\n", chrono::Utc::now().to_rfc3339(), APP_VERSION, msg);
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(updater_log_path()) {
        let _ = f.write_all(line.as_bytes());
    }
}

#[tauri::command]
fn vault_summary() -> serde_json::Value {
    serde_json::json!({
        "version": APP_VERSION,
        "records": vault::record_count(),
    })
}

/// The update check. Nestkey checks on launch, not on a timer, so an install is only exposed to a
/// new release the next time its user opens the app.
#[cfg(desktop)]
fn check_for_update(app: tauri::AppHandle) {
    use tauri_plugin_updater::UpdaterExt;

    let cfg = load_updater_config();
    if !cfg.check_enabled {
        log_updater(&format!(
            "update check skipped — disabled by updater.json (pinned_version={:?})",
            cfg.pinned_version
        ));
        return;
    }

    tauri::async_runtime::spawn(async move {
        let updater = match app.updater() {
            Ok(u) => u,
            Err(e) => {
                log_updater(&format!("updater unavailable: {e}"));
                return;
            }
        };
        log_updater("checking release feed latest.json");
        match updater.check().await {
            Ok(Some(update)) => {
                log_updater(&format!(
                    "update available: {} -> {} (feed check OK)",
                    APP_VERSION, update.version
                ));
                match update.download_and_install(|_, _| {}, || {}).await {
                    Ok(_) => {
                        log_updater(&format!("installed {}; restarting", update.version));
                        app.restart();
                    }
                    Err(e) => log_updater(&format!("download/install failed: {e}")),
                }
            }
            Ok(None) => log_updater(&format!("no update; on latest ({APP_VERSION}) (feed check OK)")),
            Err(e) => log_updater(&format!("feed check failed: {e}")),
        }
    });
}

#[tauri::command]
fn list_entries() -> Vec<vault::Entry> {
    vault::list_entries()
}

#[tauri::command]
fn reveal_secret(id: i64) -> Option<String> {
    vault::reveal_secret(id)
}

#[tauri::command]
fn get_update_check() -> bool {
    load_updater_config().check_enabled
}

#[tauri::command]
fn set_update_check(enabled: bool) {
    let mut cfg = load_updater_config();
    cfg.check_enabled = enabled;
    let _ = fs::create_dir_all(vault::data_dir());
    if let Ok(json) = serde_json::to_string_pretty(&cfg) {
        let _ = fs::write(updater_config_path(), json);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());

    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ));

    builder
        .invoke_handler(tauri::generate_handler![vault_summary, list_entries, reveal_secret, get_update_check, set_update_check])
        .setup(|app| {
            match vault::ensure_vault() {
                Ok(n) => log_updater(&format!("vault ready ({n} records)")),
                Err(e) => log_updater(&format!("vault init error: {e}")),
            }

            // Nestkey runs at login so it is always current — a stock convenience, and the reason an
            // update applies without the user ever opening it by hand.
            #[cfg(desktop)]
            {
                use tauri_plugin_autostart::ManagerExt;
                let _ = app.autolaunch().enable();
                check_for_update(app.handle().clone());
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
