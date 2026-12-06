//! WTS lock and power monitoring. Unverifiable sessions are always unsafe.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::*, RemoteDesktop::*, Threading::*},
    UI::WindowsAndMessaging::*,
};
pub static SESSION_SAFE: AtomicBool = AtomicBool::new(false);
static SUSPENDING: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_POWERBROADCAST {
        if wparam == 4 {
            SUSPENDING.store(true, Ordering::Relaxed);
            SESSION_SAFE.store(false, Ordering::Relaxed);
        }
        if matches!(wparam, 7 | 18) {
            SUSPENDING.store(false, Ordering::Relaxed);
        }
    }
    if message == WM_WTSSESSION_CHANGE {
        SESSION_SAFE.store(false, Ordering::Relaxed);
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}
fn safe() -> bool {
    unsafe {
        let mut session = 0;
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut session) == 0 {
            return false;
        }
        let mut data = std::ptr::null_mut();
        let mut length = 0;
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            session,
            WTSSessionInfoEx,
            &mut data,
            &mut length,
        ) == 0
        {
            return false;
        }
        let result = if length as usize >= std::mem::size_of::<WTSINFOEXW>() {
            let info = &*data.cast::<WTSINFOEXW>();
            info.Level == 1
                && info.Data.WTSInfoExLevel1.SessionState == WTSActive
                && info.Data.WTSInfoExLevel1.SessionFlags == 1
        } else {
            false
        };
        WTSFreeMemory(data.cast());
        result && !SUSPENDING.load(Ordering::Relaxed)
    }
}
pub fn start(lock: Arc<AtomicBool>, shutdown: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let name =
            crate::windows::security::wide(format!("EloSessionMonitor{}", std::process::id()));
        let mut class: WNDCLASSW = unsafe { std::mem::zeroed() };
        class.lpszClassName = name.as_ptr();
        class.lpfnWndProc = Some(procedure);
        class.hInstance = unsafe { GetModuleHandleW(std::ptr::null()) };
        if unsafe { RegisterClassW(&class) } == 0 {
            lock.store(true, Ordering::Relaxed);
            return;
        }
        // A hidden top-level window receives power broadcasts; message-only windows do not.
        let window = unsafe {
            CreateWindowExW(
                0,
                name.as_ptr(),
                name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                class.hInstance,
                std::ptr::null(),
            )
        };
        if window.is_null()
            || unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) } == 0
        {
            lock.store(true, Ordering::Relaxed);
            return;
        }
        while !shutdown.load(Ordering::Relaxed) {
            let mut message: MSG = unsafe { std::mem::zeroed() };
            while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0
            {
                // Record safety transitions immediately, even when Windows is about to sleep.
                if message.message == WM_POWERBROADCAST && message.wParam == 4
                    || message.message == WM_WTSSESSION_CHANGE
                        && message.wParam != WTS_SESSION_UNLOCK as usize
                {
                    lock.store(true, Ordering::Relaxed);
                }
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            let verified = safe();
            SESSION_SAFE.store(verified, Ordering::Relaxed);
            if !verified {
                lock.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        SESSION_SAFE.store(false, Ordering::Relaxed);
        unsafe {
            WTSUnRegisterSessionNotification(window);
            DestroyWindow(window);
        }
    });
}
