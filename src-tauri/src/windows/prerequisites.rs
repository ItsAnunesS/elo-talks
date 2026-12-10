//! Offline preparation of the pinned official filesystem driver, before startup verification.
use super::security::{wide, Handle};
use crate::launcher_state::{Action, Display};
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{fs::OpenOptions, io::Read, os::windows::fs::OpenOptionsExt, path::PathBuf, sync::mpsc};
use windows_sys::Win32::{
    Storage::FileSystem::FILE_SHARE_READ,
    System::{Com::*, Services::*, SystemInformation::GetSystemDirectoryW, Threading::*},
    UI::{Shell::*, WindowsAndMessaging::SW_HIDE},
};
const DRIVER_SHA256: &str = "69ff8cb37bfec3a75921c85ffd1c6370b50a9ec4ecef2cf3a009d488dcbf5465";
fn system_directory() -> Result<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    ensure!(
        length > 0 && length < buffer.len(),
        "Windows system directory unavailable"
    );
    use std::os::windows::ffi::OsStringExt;
    Ok(PathBuf::from(std::ffi::OsString::from_wide(
        &buffer[..length],
    )))
}
fn installed() -> Result<bool> {
    unsafe {
        let manager = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        ensure!(
            !manager.is_null(),
            "Filesystem driver detection unavailable"
        );
        let service = OpenServiceW(manager, wide("dokan2").as_ptr(), SERVICE_QUERY_STATUS);
        let error = windows_sys::Win32::Foundation::GetLastError();
        CloseServiceHandle(manager);
        if service.is_null() {
            ensure!(
                error == windows_sys::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST,
                "Filesystem driver detection failed"
            );
            return Ok(false);
        }
        CloseServiceHandle(service);
    }
    Ok(system_directory()?.join("drivers/dokan2.sys").is_file())
}
fn install() -> Result<()> {
    let directory = std::env::current_exe()?
        .parent()
        .context("Application directory unavailable")?
        .to_path_buf();
    let path = directory.join("prerequisites/Dokan_x64.msi");
    // Deny writes and deletion from verification until msiexec exits.
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .context("Bundled filesystem driver unavailable")?;
    ensure!(
        file.metadata()?.len() <= 64 * 1024 * 1024,
        "Filesystem driver package is too large"
    );
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        hasher.update(&buffer[..length]);
    }
    ensure!(
        hex::encode(hasher.finalize()) == DRIVER_SHA256,
        "Filesystem driver verification failed"
    );
    let executable = wide(system_directory()?.join("msiexec.exe"));
    // Windows paths cannot contain quotes. Use the fixed system installer with no shell.
    let mut arguments = std::ffi::OsString::from("/i \"");
    arguments.push(&path);
    arguments.push("\" /qn /norestart");
    let arguments = wide(arguments);
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    ensure!(
        unsafe {
            CoInitializeEx(
                std::ptr::null(),
                COINIT_APARTMENTTHREADED as u32 | COINIT_DISABLE_OLE1DDE as u32,
            )
        } >= 0,
        "Windows installer integration unavailable"
    );
    let _apartment = Apartment;
    let verb = wide("runas");
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
    info.lpVerb = verb.as_ptr();
    info.lpFile = executable.as_ptr();
    info.lpParameters = arguments.as_ptr();
    info.nShow = SW_HIDE;
    ensure!(
        unsafe { ShellExecuteExW(&mut info) } != 0,
        "Filesystem driver installation was not approved"
    );
    let process = Handle(info.hProcess);
    ensure!(
        !process.0.is_null(),
        "Filesystem driver installer did not start"
    );
    ensure!(
        unsafe { WaitForSingleObject(process.0, INFINITE) }
            == windows_sys::Win32::Foundation::WAIT_OBJECT_0,
        "Filesystem driver installer could not be monitored"
    );
    let mut code = 0;
    ensure!(
        unsafe { GetExitCodeProcess(process.0, &mut code) } != 0,
        "Filesystem driver installer status unavailable"
    );
    ensure!(
        matches!(code, 0 | 3010),
        "Filesystem driver installation failed ({code})"
    );
    ensure!(
        installed()?,
        "Filesystem driver is not available. Restart Windows and try again"
    );
    Ok(())
}
pub(crate) fn prepare(output: &mpsc::Sender<Display>) -> Result<()> {
    if !installed()? {
        output.send(Display {
            title: "Preparing Elo Talks", text: "Setting up filesystem support from the included installer. Approve the Windows administrator prompt to continue. This is only needed once.".into(),
            attention: false, installing: true, retry: false, recovery: false, fraction: None,
        }).map_err(|_| anyhow::anyhow!("Startup window is closed"))?;
        install()?;
    }
    Ok(())
}
fn preparation_loop(
    input: &mpsc::Receiver<Action>,
    output: &mpsc::Sender<Display>,
    mut prepare: impl FnMut(&mpsc::Sender<Display>) -> Result<()>,
) -> bool {
    loop {
        if prepare(output).is_ok() {
            return true;
        }
        // No update/account bypass after rejection, missing payload or an install failure.
        if output.send(Display {
            title: "Filesystem setup required", text: "Elo Talks could not prepare filesystem support. Approve the administrator prompt and try again. If Windows requested a restart, restart your computer first.".into(),
            attention: true, installing: false, retry: true, recovery: false, fraction: None,
        }).is_err() { return false; }
        match input.recv() {
            Ok(Action::Retry) => continue,
            Ok(Action::Quit) | Err(_) => return false,
            Ok(Action::Recover) => continue,
        }
    }
}
pub(crate) fn worker(
    runtime: PathBuf,
    input: mpsc::Receiver<Action>,
    output: mpsc::Sender<Display>,
) {
    std::thread::spawn(move || {
        if preparation_loop(&input, &output, prepare) {
            crate::launcher_state::worker(runtime, input, output);
        } else {
            loop {
                if crate::ipc::rpc(
                    &runtime,
                    crate::ipc::Request {
                        op: "quit".into(),
                        data: serde_json::json!({}),
                    },
                )
                .is_ok()
                {
                    break;
                }
                if output
                    .send(Display {
                        title: "Could not close Elo Talks",
                        text:
                            "The startup controller did not respond. Try closing Elo Talks again."
                                .into(),
                        attention: true,
                        installing: false,
                        retry: false,
                        recovery: false,
                        fraction: None,
                    })
                    .is_err()
                {
                    break;
                }
                if !matches!(input.recv(), Ok(Action::Quit)) {
                    break;
                }
            }
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_setup_cannot_continue_and_offers_retry_or_quit() {
        let (actions, input) = mpsc::channel();
        let (output, displays) = mpsc::channel();
        actions.send(Action::Retry).unwrap();
        actions.send(Action::Quit).unwrap();
        let mut attempts = 0;
        assert!(!preparation_loop(&input, &output, |_| {
            attempts += 1;
            anyhow::bail!("Synthetic rejected setup")
        }));
        assert_eq!(attempts, 2);
        for display in displays.try_iter() {
            assert!(display.attention && display.retry && !display.installing);
            assert!(!display.recovery);
        }
    }
    #[test]
    fn only_successful_setup_reaches_startup_verification() {
        let (actions, input) = mpsc::channel();
        let (output, displays) = mpsc::channel();
        actions.send(Action::Retry).unwrap();
        let mut attempts = 0;
        assert!(preparation_loop(&input, &output, |_| {
            attempts += 1;
            ensure!(attempts == 2, "Synthetic first attempt failed");
            Ok(())
        }));
        assert_eq!(attempts, 2);
        assert_eq!(displays.try_iter().count(), 1);
    }
}
