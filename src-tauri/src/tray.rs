use crate::AppState;
use std::sync::Mutex;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_notification::NotificationExt;
use zap_core::device::{DeviceState, DeviceStatus};

const TRAY_ID: &str = "main";

static LAST_LINES: Mutex<Vec<Line>> = Mutex::new(Vec::new());

#[derive(Debug, PartialEq)]
pub enum Line {
    Item {
        id: String,
        label: String,
        enabled: bool,
    },
    Separator,
}

fn item(id: impl Into<String>, label: impl Into<String>, enabled: bool) -> Line {
    Line::Item {
        id: id.into(),
        label: label.into(),
        enabled,
    }
}

pub fn state_label(state: &DeviceState) -> String {
    match state {
        DeviceState::Connecting => "Connecting…".into(),
        DeviceState::AwaitingAuth => "Tap Allow on your phone".into(),
        DeviceState::NeedsDebugging => "Needs USB debugging".into(),
        DeviceState::Busy => "Quit adb / Android Studio, then reconnect".into(),
        DeviceState::Ready => "Connected".into(),
        DeviceState::Mounted { uploading: 0, .. } => "Mounted".into(),
        DeviceState::Mounted { uploading: 1, .. } => "Uploading 1 file…".into(),
        DeviceState::Mounted { uploading, .. } => format!("Uploading {uploading} files…"),
        DeviceState::Ejecting => "Ejecting…".into(),
        DeviceState::Error { message } => format!("Error: {message}"),
    }
}

pub fn menu_model(devices: &[DeviceStatus]) -> Vec<Line> {
    let mut lines = Vec::new();
    if devices.is_empty() {
        lines.push(item("none", "No phones connected", false));
    }
    for d in devices {
        let action = match &d.state {
            DeviceState::Mounted { .. } => Some(format!("open:{}", d.id)),
            DeviceState::NeedsDebugging => Some(format!("setup:{}", d.id)),
            DeviceState::Ready => Some(format!("mount:{}", d.id)),
            _ => None,
        };
        let label = format!("{} — {}", d.name, state_label(&d.state));
        let enabled = action.is_some();
        lines.push(item(
            action.unwrap_or_else(|| format!("info:{}", d.id)),
            label,
            enabled,
        ));
        if matches!(d.state, DeviceState::Mounted { .. }) {
            lines.push(item(
                format!("eject:{}", d.id),
                format!("Eject {}", d.name),
                true,
            ));
        }
    }
    lines.push(Line::Separator);
    lines.push(item("settings", "Settings…", true));
    lines.push(item("quit", "Quit Android ZAP", true));
    lines
}

fn build_menu(app: &AppHandle, lines: &[Line]) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::new(app)?;
    for line in lines {
        match line {
            Line::Separator => menu.append(&PredefinedMenuItem::separator(app)?)?,
            Line::Item { id, label, enabled } => menu.append(&MenuItem::with_id(
                app,
                id.as_str(),
                label,
                *enabled,
                None::<&str>,
            )?)?,
        }
    }
    Ok(menu)
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let menu = build_menu(app, &menu_model(&[]))?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(Image::from_bytes(include_bytes!("../icons/tray.png"))?)
        .tooltip("Android ZAP")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
        .build(app)?;
    Ok(())
}

fn menu_changed(last: &[Line], next: &[Line]) -> bool {
    last != next
}

pub fn refresh(app: &AppHandle, devices: &[DeviceStatus]) {
    let lines = menu_model(devices);
    if !menu_changed(
        &LAST_LINES.lock().unwrap_or_else(|e| e.into_inner()),
        &lines,
    ) {
        return;
    }
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        tracing::warn!("tray icon not found, cannot refresh menu");
        return;
    };
    let menu = match build_menu(app, &lines) {
        Ok(menu) => menu,
        Err(e) => {
            tracing::warn!("failed to build tray menu: {e}");
            return;
        }
    };
    match tray.set_menu(Some(menu)) {
        Ok(()) => *LAST_LINES.lock().unwrap_or_else(|e| e.into_inner()) = lines,
        Err(e) => tracing::warn!("failed to set tray menu: {e}"),
    }
}

fn on_menu(app: &AppHandle, id: &str) {
    let manager = app.state::<AppState>().manager.clone();
    let (action, arg) = id.split_once(':').unwrap_or((id, ""));
    let arg = arg.to_string();
    match action {
        "open" => {
            tauri::async_runtime::spawn(async move {
                if let Some(mount_point) = manager.mount_point(&arg).await {
                    crate::open_in_finder(&mount_point);
                }
            });
        }
        "eject" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(message) = manager.eject(&arg).await {
                    let _ = app
                        .notification()
                        .builder()
                        .title("Couldn't eject")
                        .body(message)
                        .show();
                }
            });
        }
        "mount" => {
            tauri::async_runtime::spawn(async move {
                if let Err(e) = manager.mount(&arg).await {
                    tracing::warn!("mount {arg} failed: {e}");
                }
            });
        }
        "setup" => crate::show_window(app, "setup"),
        "settings" => crate::show_window(app, "general"),
        "quit" => crate::quit(app),
        _ => {}
    }
}

#[cfg(test)]
#[path = "tray_tests.rs"]
mod tests;
