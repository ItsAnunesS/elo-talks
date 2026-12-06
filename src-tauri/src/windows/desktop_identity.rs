//! One identity for the native window, start-menu shortcut and toast notifications.
pub const APP_ID: &str = "dev.anuness.elotalks";
pub fn prepare() {
    let id = crate::windows::security::wide(APP_ID);
    unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
}
pub fn apply(_window: &tauri::Window) -> anyhow::Result<()> {
    prepare();
    Ok(())
}
