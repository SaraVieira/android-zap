mod commands;
mod tray;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_notification::NotificationExt;
use zap_core::device::{DeviceManager, ManagerPaths, Notice};

pub struct AppState {
    pub manager: DeviceManager,
}

static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

fn begin_shutdown(flag: &AtomicBool) -> bool {
    !flag.swap(true, Ordering::SeqCst)
}

pub fn quit(app: &AppHandle) {
    if !begin_shutdown(&SHUTTING_DOWN) {
        return;
    }
    let manager = app.state::<AppState>().manager.clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if tokio::time::timeout(Duration::from_secs(10), manager.shutdown())
            .await
            .is_err()
        {
            tracing::warn!("shutdown timed out, exiting anyway");
        }
        app.exit(0);
    });
}

pub fn open_in_finder(path: &Path) {
    let path: PathBuf = path.to_path_buf();
    tauri::async_runtime::spawn(async move {
        match tokio::process::Command::new("/usr/bin/open")
            .arg(&path)
            .status()
            .await
        {
            Ok(status) if status.success() => {}
            Ok(status) => tracing::warn!("open {} exited with {status}", path.display()),
            Err(e) => tracing::warn!("failed to run open {}: {e}", path.display()),
        }
    });
}

pub fn show_window(app: &AppHandle, tab: &str) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
        let _ = window.emit("show-tab", tab);
    }
}

fn handle_notice(app: &AppHandle, manager: &DeviceManager, notice: Notice) {
    match notice {
        Notice::Mounted { mount_point } => {
            if manager.config().open_finder_on_mount {
                open_in_finder(&mount_point);
            }
        }
        Notice::UploadsLost {
            name,
            files,
            saved_to,
        } => {
            let mut body = format!(
                "{} upload(s) didn't finish: {}.",
                files.len(),
                files.join(", ")
            );
            if let Some(folder) = saved_to {
                body.push_str(&format!(" Copies are saved in {}.", folder.display()));
            }
            let _ = app
                .notification()
                .builder()
                .title(format!("{name} was disconnected"))
                .body(body)
                .show();
        }
        Notice::NeedsDebugging => {
            if !manager.config().setup_guide_seen {
                show_window(app, "setup");
            }
        }
    }
}

pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .try_init();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_window(app, "general")
        }))
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_devices,
            commands::get_config,
            commands::set_config,
            commands::eject,
            commands::open_in_finder
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let paths = ManagerPaths {
                app_dir: app.path().app_data_dir()?,
                cache_dir: app.path().app_cache_dir()?,
                mount_base: app.path().home_dir()?.join("Android ZAP"),
            };
            let (manager, mut notices) = DeviceManager::new(paths);
            app.manage(AppState {
                manager: manager.clone(),
            });
            tray::create(app.handle())?;

            tauri::async_runtime::spawn(manager.clone().run());

            let handle = app.handle().clone();
            let mut statuses = manager.subscribe();
            tauri::async_runtime::spawn(async move {
                while statuses.changed().await.is_ok() {
                    let list = statuses.borrow_and_update().clone();
                    tray::refresh(&handle, &list);
                    let _ = handle.emit("devices-changed", &list);
                }
            });

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Some(notice) = notices.recv().await {
                    handle_notice(&handle, &manager, notice);
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Android ZAP")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested {
                api, code: None, ..
            } = event
            {
                api.prevent_exit();
                quit(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_shutdown_request_proceeds() {
        let flag = AtomicBool::new(false);
        assert!(begin_shutdown(&flag));
        assert!(!begin_shutdown(&flag));
    }
}
