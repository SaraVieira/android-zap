use crate::AppState;
use tauri::State;
use zap_core::config::Config;
use zap_core::device::DeviceStatus;

#[tauri::command]
pub fn get_devices(state: State<'_, AppState>) -> Vec<DeviceStatus> {
    state.manager.statuses()
}

#[tauri::command]
pub fn get_config(state: State<'_, AppState>) -> Config {
    state.manager.config()
}

#[tauri::command]
pub fn set_config(state: State<'_, AppState>, config: Config) -> Result<(), String> {
    state.manager.set_config(config).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn eject(state: State<'_, AppState>, id: String) -> Result<Vec<String>, String> {
    state.manager.eject(&id).await
}

#[tauri::command]
pub async fn open_in_finder(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mount_point = state
        .manager
        .mount_point(&id)
        .await
        .ok_or("This phone is not mounted")?;
    crate::open_in_finder(&mount_point);
    Ok(())
}
