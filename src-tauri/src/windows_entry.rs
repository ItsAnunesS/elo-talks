#![cfg(windows)]
/// The official CEF bootstrap owns the sandbox broker throughout this call.
///
/// # Safety
/// Called only by the matching CEF bootstrap executable, on its main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn RunWinMain(
    _instance: *mut std::ffi::c_void,
    _command_line: *mut u16,
    _show: i32,
    sandbox: *mut std::ffi::c_void,
    _version: *mut std::ffi::c_void,
) -> i32 {
    if sandbox.is_null() {
        return 1;
    }
    unsafe {
        tauri_runtime_cef::initialize_windows_broker(sandbox);
    }
    // Renderer/GPU helpers never enter the controller or receive vault access.
    if std::env::args_os().any(|arg| arg.to_string_lossy().starts_with("--type=")) {
        tauri_runtime_cef::run_cef_helper_process();
        return 0;
    }
    main();
    0
}

include!("main.rs");
