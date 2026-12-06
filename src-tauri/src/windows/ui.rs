//! Native dialogs and bounded clipboard access. Remote pages never call these APIs.
use anyhow::{ensure, Result};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicIsize, Ordering},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Com::*, DataExchange::*},
    UI::{
        Controls::{Dialogs::*, *},
        Shell::*,
        WindowsAndMessaging::*,
    },
};
static PARENT: AtomicIsize = AtomicIsize::new(0);
pub fn set_parent(window: isize) {
    PARENT.store(window, Ordering::Relaxed);
}
unsafe extern "system" fn consent_timer(
    window: HWND,
    message: u32,
    elapsed: WPARAM,
    _data: LPARAM,
    _reference: isize,
) -> i32 {
    if message == TDN_TIMER as u32 && elapsed >= 60000 {
        unsafe {
            SendMessageW(window, TDM_CLICK_BUTTON as u32, IDCANCEL as usize, 0);
        }
    }
    0
}
pub fn ask_media(name: &str, audio: bool, video: bool) -> bool {
    let title = super::security::wide("Elo Talks - device permission");
    let devices = match (audio, video) {
        (true, true) => "camera and microphone",
        (true, false) => "microphone",
        _ => "camera",
    };
    let text = super::security::wide(format!("Allow the {devices} for {name}?"));
    let note = super::security::wide(
        "Access applies only to this WhatsApp account. You can change it in device settings.",
    );
    let mut config: TASKDIALOGCONFIG = unsafe { std::mem::zeroed() };
    config.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
    config.hwndParent = PARENT.load(Ordering::Relaxed) as HWND;
    config.pszWindowTitle = title.as_ptr();
    config.pszMainInstruction = text.as_ptr();
    config.pszContent = note.as_ptr();
    config.dwFlags =
        TDF_ALLOW_DIALOG_CANCELLATION | TDF_CALLBACK_TIMER | TDF_POSITION_RELATIVE_TO_WINDOW;
    config.dwCommonButtons = TDCBF_YES_BUTTON | TDCBF_NO_BUTTON;
    config.nDefaultButton = IDNO;
    config.pfCallback = Some(consent_timer);
    let mut button = IDNO;
    (unsafe {
        TaskDialogIndirect(
            &config,
            &mut button,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    }) >= 0
        && button == IDYES
}
pub fn choose_file(
    save: bool,
    title: &str,
    suggested: &str,
    extension: &str,
) -> Result<Option<PathBuf>> {
    let title = title.to_owned();
    let suggested = suggested.to_owned();
    let extension = extension.to_owned();
    // Dialogs run in a fresh STA, independent from CEF's own COM apartment.
    std::thread::spawn(move || -> Result<Option<PathBuf>> {
        let initialized =
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        ensure!(initialized >= 0, "File dialog unavailable");
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe {
                    CoUninitialize();
                }
            }
        }
        let _com = Com;
        let title = super::security::wide(title);
        let ext = super::security::wide(&extension);
        let mut filename = vec![0u16; 32768];
        let proposed = super::security::wide(suggested);
        ensure!(proposed.len() < filename.len(), "Invalid filename");
        filename[..proposed.len()].copy_from_slice(&proposed);
        let filter = if extension.is_empty() {
            super::security::wide("All files\0*.*\0")
        } else {
            super::security::wide(format!("Elo Talks encrypted backup\0*.{extension}\0"))
        };
        let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
        dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = PARENT.load(Ordering::Relaxed) as HWND;
        dialog.lpstrTitle = title.as_ptr();
        dialog.lpstrFile = filename.as_mut_ptr();
        dialog.nMaxFile = filename.len() as u32;
        dialog.lpstrFilter = filter.as_ptr();
        dialog.lpstrDefExt = ext.as_ptr();
        dialog.Flags = OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            };
        let ok = unsafe {
            if save {
                GetSaveFileNameW(&mut dialog)
            } else {
                GetOpenFileNameW(&mut dialog)
            }
        };
        if ok == 0 {
            ensure!(
                unsafe { CommDlgExtendedError() } == 0,
                "File dialog unavailable"
            );
            return Ok(None);
        }
        let count = filename
            .iter()
            .position(|&value| value == 0)
            .ok_or_else(|| anyhow::anyhow!("Invalid filename"))?;
        let value = String::from_utf16(&filename[..count])?;
        ensure!(!value.starts_with(r"\\"), "Choose a file on a local disk");
        let path = PathBuf::from(value);
        ensure!(path.is_absolute(), "Choose an absolute local path");
        Ok(Some(path))
    })
    .join()
    .map_err(|_| anyhow::anyhow!("File dialog unavailable"))?
}
pub fn clipboard_files() -> Result<Option<Vec<PathBuf>>> {
    const CF_HDROP: u32 = 15;
    if unsafe { IsClipboardFormatAvailable(CF_HDROP) } == 0 {
        return Ok(None);
    }
    ensure!(
        unsafe { OpenClipboard(std::ptr::null_mut()) } != 0,
        "Clipboard unavailable"
    );
    struct Clipboard;
    impl Drop for Clipboard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }
    let _clipboard = Clipboard;
    let drop = unsafe { GetClipboardData(CF_HDROP) };
    ensure!(!drop.is_null(), "Clipboard unavailable");
    let count = unsafe { DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0) };
    ensure!(count > 0 && count <= 20, "Choose at most twenty files");
    let mut result = vec![];
    for index in 0..count {
        let length = unsafe { DragQueryFileW(drop, index, std::ptr::null_mut(), 0) };
        ensure!(length > 0 && length <= 4096, "Invalid copied filename");
        let mut text = vec![0u16; length as usize + 1];
        ensure!(
            unsafe { DragQueryFileW(drop, index, text.as_mut_ptr(), text.len() as u32) } == length,
            "Clipboard changed"
        );
        result.push(PathBuf::from(String::from_utf16(&text[..length as usize])?));
    }
    Ok(Some(result))
}
pub fn monitor_shutdown(app: &tauri::AppHandle) -> Result<()> {
    use tauri::Manager;
    let event = super::platform::stop_event(std::process::id())?;
    let app = app.clone();
    std::thread::spawn(move || {
        event.wait();
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            for window in handle.windows().values() {
                let _ = window.hide();
            }
            for view in handle.webviews().values() {
                let _ = view.close();
            }
            handle.exit(0);
        });
    });
    Ok(())
}

pub fn startup_error(error: &str) {
    let bounded: String = error
        .chars()
        .filter(|c| !c.is_control())
        .take(500)
        .collect();
    let message = super::security::wide(format!(
        "{bounded}\n\nKeep your existing vault data when repairing or reinstalling Elo Talks."
    ));
    let title = super::security::wide("Elo Talks could not start");
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}
