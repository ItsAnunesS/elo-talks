//! Windows-only DLL loaded by the matching official CEF bootstrap in CI.
#![cfg(windows)]
#[path = "windows/smoke.rs"]
mod windows_smoke;
/// Entry point supplied by the official CEF bootstrap.
///
/// # Safety
/// Arguments and broker must come from the matching CEF bootstrap executable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn RunWinMain(
    _instance: *mut std::ffi::c_void,
    _command_line: *mut u16,
    _show: i32,
    broker: *mut std::ffi::c_void,
    _version: *mut std::ffi::c_void,
) -> i32 {
    if broker.is_null() {
        return 1;
    }
    unsafe {
        tauri_runtime_cef::initialize_windows_broker(broker);
    }
    if std::env::args_os().any(|arg| arg.to_string_lossy().starts_with("--type=")) {
        tauri_runtime_cef::run_cef_helper_process();
        return 0;
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--vault-worker")
    {
        main();
        return 0;
    }
    match windows_smoke::run() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("Windows synthetic smoke failed: {error:#}");
            1
        }
    }
}

/// Entry point for the official console bootstrap used by disposable CI tests.
///
/// # Safety
/// Arguments and broker must come from the matching CEF bootstrap executable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn RunConsoleMain(
    _argc: i32,
    _argv: *mut *mut std::ffi::c_char,
    broker: *mut std::ffi::c_void,
    version: *mut std::ffi::c_void,
) -> i32 {
    unsafe {
        RunWinMain(
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            broker,
            version,
        )
    }
}

include!("main.rs");
