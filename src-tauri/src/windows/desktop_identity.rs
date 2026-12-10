//! One identity for the native window, start-menu shortcut and toast notifications.
use tauri::Manager;
pub const APP_ID: &str = "dev.anuness.elotalks";
pub fn prepare() {
    let id = crate::windows::security::wide(APP_ID);
    unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
}
pub fn apply(window: &tauri::Window) -> anyhow::Result<()> {
    prepare();
    let icon = window
        .app_handle()
        .default_window_icon()
        .ok_or_else(|| anyhow::anyhow!("Application icon unavailable"))?;
    window.set_icon(icon.clone())?;
    Ok(())
}
